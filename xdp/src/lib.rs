#![cfg(feature = "agave-unstable-api")]
//! Agave's `agave_xdp` API, served by the `allnodes-xdp` library, which carries this
//! crate's modules under the same names.

pub use allnodes_xdp::{
    InterfaceIpError, default_device_ipv4, ecn_codepoint, interface_ipv4, transmitter, tx_layout,
};
#[cfg(target_os = "linux")]
pub use allnodes_xdp::{
    LoadXdpProgramError, Routing, XdpQuicSocket, add_rx_port, bond, bpf_sys, device, dispatcher,
    ethtool, gre, load_rx_program, load_xdp_program, netlink, packet, plan, privileges,
    queue_alloc, register_xsk, reset, route, route_monitor, runtime, socket, tx_loop, umem,
};
