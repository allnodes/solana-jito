
use {
    crate::commands::{FromClapArgMatches, Result},
    clap::{App, Arg, ArgMatches, SubCommand, value_t},
};

pub const COMMAND: &str = "reset-xdp-interface";

#[derive(Debug, PartialEq)]
pub struct ResetXdpInterfaceArgs {
    pub interface: String,
    pub combined: Option<u32>,
    pub ports: Option<Vec<u16>>,
    pub all_ports: bool,
}

impl FromClapArgMatches for ResetXdpInterfaceArgs {
    fn from_clap_arg_match(matches: &ArgMatches) -> Result<Self> {
        Ok(ResetXdpInterfaceArgs {
            interface: value_t!(matches, "interface", String)?,
            all_ports: matches.is_present("all_ports"),
            combined: match matches.value_of("combined") {
                Some(_) => Some(value_t!(matches, "combined", u32)?),
                None => None,
            },
            ports: matches
                .values_of("ports")
                .map(|values| {
                    values
                        .map(|v| v.parse::<u16>())
                        .collect::<std::result::Result<Vec<u16>, _>>()
                })
                .transpose()
                .map_err(|err: std::num::ParseIntError| {
                    crate::commands::Error::Dynamic(err.to_string().into())
                })?,
        })
    }
}

pub fn command<'a>() -> App<'a, 'a> {
    SubCommand::with_name(COMMAND)
        .about("Undo the network interface configuration made for XDP")
        .arg(
            Arg::with_name("interface")
                .long("interface")
                .value_name("NAME")
                .takes_value(true)
                .required(true)
                .help(
                    "Interface the validator was started with (--xdp-interface). If it is a bond \
                     master, every slave is reset",
                ),
        )
        .arg(
            Arg::with_name("ports")
                .long("ports")
                .value_name("PORT")
                .takes_value(true)
                .multiple(true)
                .use_delimiter(true)
                .validator(|value| value.parse::<u16>().map(|_| ()).map_err(|err| err.to_string()))
                .help(
                    "Only remove the steering rules for these UDP ports. Defaults to the ports \
                     the validator steers, which is what the startup path claims ownership of; \
                     pass --all-ports to remove every destination-port rule on the interface, \
                     including another program's",
                ),
        )
        .arg(
            Arg::with_name("all_ports")
                .long("all-ports")
                .takes_value(false)
                .conflicts_with("ports")
                .help(
                    "Remove EVERY destination-port steering rule on the interface, not only the \
                     validator's. Only correct when nothing else on this machine steers traffic \
                     of its own",
                ),
        )
        .arg(
            Arg::with_name("combined")
                .long("combined")
                .value_name("COUNT")
                .takes_value(true)
                .help(
                    "Set the combined channel count back to COUNT. Defaults to what the \
                     interface had before the validator grew it, which the validator records \
                     when it configures the queues; left untouched when there is no such record, \
                     since guessing would be a change rather than a revert",
                ),
        )
}

#[cfg(target_os = "linux")]
fn default_ports() -> Vec<u16> {
    let (start, end) = solana_net_utils::VALIDATOR_PORT_RANGE;
    (start..end).collect()
}

#[cfg(target_os = "linux")]
pub fn execute(matches: &ArgMatches) -> Result<()> {
    use agave_xdp::reset::{ChannelReset, Ports, ResetError, ResetOptions};

    let ResetXdpInterfaceArgs {
        interface,
        combined,
        ports,
        all_ports,
    } = ResetXdpInterfaceArgs::from_clap_arg_match(matches)?;

    let ours = default_ports();
    let ports = match (&ports, all_ports) {
        (Some(ports), _) => Ports::Only(ports),
        (None, true) => Ports::Every,
        (None, false) => Ports::Only(&ours),
    };

    let devices = agave_xdp::bond::physical_devices(&interface)?;
    if devices.len() > 1 {
        println!("{interface} is a bond over {}", devices.join(", "));
    }

    let report = match agave_xdp::reset::reset_interface(&interface, &ResetOptions { ports, combined }) {
        Ok(report) => report,
        Err(err @ ResetError::MissingCapabilities { .. }) => {
            return Err(crate::commands::Error::Dynamic(
                format!(
                    "{err}. Run this from a validator binary that already carries the \
                     capabilities it runs with (the one you started the node with does), or, \
                     failing that, as root. Do not `setcap` these on their own onto a validator \
                     binary: setcap replaces the whole set, so it would take away the rest"
                )
                .into(),
            ));
        }
        Err(err) => return Err(crate::commands::Error::Dynamic(err.to_string().into())),
    };

    for record in &report.records {
        println!(
            "removed {} of a stopped run, with the {} steering rule(s) it recorded",
            record.path, record.rule_count
        );
    }
    for reset in &report.devices {
        let device = &reset.device;
        let ids = |ids: &[u32]| ids.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
        if !reset.members.is_empty() {
            println!(
                "{device}: took the XDP program(s) of a stopped run ({}) out of the chain",
                ids(&reset.members)
            );
        }
        match (reset.detached, reset.kept) {
            (Some(detached), _) => println!("{device}: detached XDP program id {}", detached.prog_id),
            (None, Some(kept)) => println!(
                "{device}: XDP program id {kept} stays attached: it is not ours to remove"
            ),
            (None, None) => println!("{device}: no XDP program attached"),
        }
        if !reset.markers.is_empty() {
            println!("{device}: removed the records of {}", ids(&reset.markers));
        }
        for path in &reset.state {
            println!("{device}: removed {path}");
        }

        if matches!(ports, Ports::Every) && !reset.rules.is_empty() {
            println!(
                "{device}: removed every destination-port rule, including any belonging to \
                 another program sharing this interface (--all-ports)"
            );
        }
        if reset.rules.is_empty() {
            println!("{device}: no flow-steering rules of ours");
        }
        for rule in &reset.rules {
            match rule.context {
                Some(context) => println!(
                    "{device}: removed steering rule {} (udp/{} -> RSS context {context}) and the \
                     context",
                    rule.slot, rule.port
                ),
                None => println!(
                    "{device}: removed steering rule {} (udp/{} -> receive queue {})",
                    rule.slot, rule.port, rule.queue
                ),
            }
        }

        match reset.channels {
            Some(ChannelReset::Already { count, .. }) => {
                println!("{device}: combined channels already {count}")
            }
            Some(ChannelReset::Set { from, to, recorded }) => println!(
                "{device}: combined channels {from} -> {to}{}",
                if recorded { " (as recorded before XDP grew them)" } else { "" }
            ),
            Some(ChannelReset::Unrecorded { count }) => println!(
                "{device}: combined channels left at {count} — nothing recorded what they were \
                 before (--combined COUNT to set them)"
            ),
            None => {}
        }
    }

    if report.complete() {
        return Ok(());
    }
    for failure in &report.failures {
        eprintln!(
            "{}: {} — {}",
            failure.device.as_deref().or(failure.path.as_deref()).unwrap_or("-"),
            failure.error,
            failure.remedy
        );
    }
    Err(crate::commands::Error::Dynamic(
        "the interface was not reset completely; every other step was carried out, and what \
         failed is listed above"
            .into(),
    ))
}

#[cfg(not(target_os = "linux"))]
pub fn execute(_matches: &ArgMatches) -> Result<()> {
    Err(crate::commands::Error::Dynamic(
        "XDP is only supported on Linux".into(),
    ))
}

