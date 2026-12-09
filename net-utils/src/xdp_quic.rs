
use {
    agave_xdp::{Routing, transmitter::XdpSender},
    quinn::AsyncUdpSocket,
    std::{
        error::Error,
        io,
        net::Ipv4Addr,
        sync::{Arc, Mutex, OnceLock},
    },
};

pub use agave_xdp::runtime::QuicReceive;

type QuicReceivesByPort = Vec<(u16, Vec<QuicReceive>)>;
static QUIC_RECEIVES: OnceLock<Mutex<QuicReceivesByPort>> = OnceLock::new();

static ROUTING: OnceLock<Routing> = OnceLock::new();

pub fn hold_routing(routing: Routing) -> Result<&'static Routing, Box<dyn Error>> {
    if ROUTING.set(routing).is_err() {
        return Err("the XDP route view was installed twice in one process".into());
    }
    ROUTING
        .get()
        .ok_or_else(|| "the XDP route view is missing after install".into())
}

pub fn hold_sockets(sockets: QuicReceivesByPort) -> Result<(), Box<dyn Error>> {
    for (port, built) in &sockets {
        log::debug!("xdp: {} quic receive queue(s) held for udp/{port}", built.len());
    }
    if QUIC_RECEIVES.set(Mutex::new(sockets)).is_err() {
        return Err("XDP QUIC receive sockets were installed twice in one process".into());
    }
    Ok(())
}

pub fn attach(port: u16) -> Vec<QuicReceive> {
    let Some(installed) = QUIC_RECEIVES.get() else {
        return Vec::new();
    };
    let taken = {
        let mut installed = installed
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match installed.iter().position(|(held, _)| *held == port) {
            Some(index) => installed.remove(index).1,
            None => return Vec::new(),
        }
    };
    if let Err(err) = agave_xdp::runtime::add_installed_rx_port(port) {
        log::warn!(
            "xdp: udp/{port} stays on the kernel receive path, {err}. Throughput on that port is \
             what it would be without XDP."
        );
        return Vec::new();
    }
    log::info!(
        "xdp: receive accelerated on udp/{port} ({})",
        taken
            .iter()
            .map(|receive| format!("{} queue {}", receive.device(), receive.queue()))
            .collect::<Vec<_>>()
            .join(", ")
    );
    taken
}

pub(crate) fn into_socket(
    receive: QuicReceive,
    socket: std::net::UdpSocket,
    src_ip: Ipv4Addr,
    xdp_sender: XdpSender,
) -> io::Result<Arc<dyn AsyncUdpSocket>> {
    let routing = ROUTING
        .get()
        .ok_or_else(|| io::Error::other("no XDP route view is installed in this process"))?;
    Ok(receive.into_socket(socket, src_ip, xdp_sender, routing)?)
}
