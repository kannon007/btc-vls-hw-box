//! Isolated RMII Ethernet (`LAN8720A` + `HR911105A` 1500Vrms MagJack) + `smoltcp` TCP server.
//!
//! DMA architecture:
//! - STM32H743 Ethernet MAC is on D2 AHB1 and CANNOT access DTCM (0x2000_0000).
//! - All ETH DMA descriptors and packet buffers (`ETH_DES_RING`) live in `#[link_section = ".sram3_eth"]`
//!   at `0x3004_0000` (D2 SRAM3, 32 KiB), configured via Cortex-M7 MPU as Non-Cacheable!
//! - TCP socket RX/TX ring buffers live in `#[link_section = ".sram12"]` (D2 SRAM1/2), supporting
//!   sustained non-blocking VLS + Noise XK framed traffic without stalling the signer core.

use core::mem::MaybeUninit;
use smoltcp::iface::{Config, Interface, SocketHandle, SocketSet, SocketStorage};
use smoltcp::socket::tcp;
use smoltcp::time::Instant;
use smoltcp::wire::{EthernetAddress, IpAddress, IpCidr, Ipv4Address};
use stm32h7xx_hal::ethernet::{self, EthernetDMA, EthernetMAC, StationManagement};

/// Default VLS Hardware Box TCP port (Noise XK mutually authenticated server).
pub const VLS_TCP_PORT: u16 = 7700;

/// Default static IPv4 for isolated point-to-point / dedicated signing VLAN.
pub const DEFAULT_IPV4: [u8; 4] = [192, 168, 77, 2];
pub const DEFAULT_PREFIX_LEN: u8 = 24;

/// Ethernet DMA descriptor ring (4 TX + 4 RX descriptors @ ~1536 bytes each = ~12.5 KiB)
/// placed in D2 SRAM3 (MPU non-cacheable!).
#[link_section = ".sram3_eth"]
static mut ETH_DES_RING: MaybeUninit<ethernet::DesRing<4, 4>> = MaybeUninit::uninit();

/// TCP socket ring buffers placed in D2 SRAM1/2 (16 KiB RX + 16 KiB TX).
#[link_section = ".sram12"]
static mut TCP_RX_BUF: [u8; 16384] = [0u8; 16384];
#[link_section = ".sram12"]
static mut TCP_TX_BUF: [u8; 16384] = [0u8; 16384];

/// Initialize the static Ethernet DMA descriptor ring in D2 SRAM3.
///
/// # Safety
/// Must be called exactly once during board initialization after MPU marks
/// `.sram3_eth` (`0x3004_0000`, 32 KiB) as Non-Cacheable.
pub unsafe fn take_des_ring() -> &'static mut ethernet::DesRing<4, 4> {
    (*core::ptr::addr_of_mut!(ETH_DES_RING)).write(ethernet::DesRing::new())
}

/// Non-blocking `smoltcp` IPv4/TCP VLS network stack over STM32H7 RMII Ethernet.
pub struct EthNetStack {
    dma: EthernetDMA<4, 4>,
    iface: Interface,
    sockets: SocketSet<'static>,
    vls_handle: SocketHandle,
    ipv4: [u8; 4],
}

impl EthNetStack {
    /// Create a new `smoltcp` network stack bound to `EthernetDMA<4, 4>`.
    ///
    /// # Safety
    /// Caller must invoke at most once (takes static TCP ring buffers).
    pub unsafe fn new(
        mut dma: EthernetDMA<4, 4>,
        mac_addr: [u8; 6],
        ipv4: [u8; 4],
        socket_storage: &'static mut [SocketStorage<'static>],
    ) -> Self {
        let hw_addr = EthernetAddress(mac_addr);
        let config = Config::new(hw_addr.into());
        let mut iface = Interface::new(config, &mut dma, Instant::from_millis(0));
        iface.update_ip_addrs(|addrs| {
            let _ = addrs.push(IpCidr::new(
                IpAddress::Ipv4(Ipv4Address::from_bytes(&ipv4)),
                DEFAULT_PREFIX_LEN,
            ));
        });

        let rx_buf = tcp::SocketBuffer::new(&mut (&mut *core::ptr::addr_of_mut!(TCP_RX_BUF))[..]);
        let tx_buf = tcp::SocketBuffer::new(&mut (&mut *core::ptr::addr_of_mut!(TCP_TX_BUF))[..]);
        let mut tcp_sock = tcp::Socket::new(rx_buf, tx_buf);
        let _ = tcp_sock.listen(VLS_TCP_PORT);

        let mut sockets = SocketSet::new(socket_storage);
        let vls_handle = sockets.add(tcp_sock);

        Self {
            dma,
            iface,
            sockets,
            vls_handle,
            ipv4,
        }
    }

    /// Poll `smoltcp` interface and ensure the VLS TCP socket stays listening after client disconnect.
    pub fn poll(&mut self, now_ms: i64) {
        let ts = Instant::from_millis(now_ms);
        let _ = self.iface.poll(ts, &mut self.dma, &mut self.sockets);

        let sock = self.sockets.get_mut::<tcp::Socket>(self.vls_handle);
        if !sock.is_open() && !sock.is_listening() {
            let _ = sock.listen(VLS_TCP_PORT);
        }
    }

    /// Non-blocking read of available bytes from the connected VLS Noise XK TCP peer.
    pub fn read_nonblocking(&mut self, out: &mut [u8]) -> usize {
        let sock = self.sockets.get_mut::<tcp::Socket>(self.vls_handle);
        if sock.can_recv() {
            sock.recv_slice(out).unwrap_or(0)
        } else {
            0
        }
    }

    /// Non-blocking write of encoded Noise XK / VLS response bytes to the connected TCP peer.
    pub fn write_nonblocking(&mut self, data: &[u8]) -> usize {
        let sock = self.sockets.get_mut::<tcp::Socket>(self.vls_handle);
        if sock.can_send() {
            sock.send_slice(data).unwrap_or(0)
        } else {
            0
        }
    }

    pub fn is_peer_connected(&self) -> bool {
        let sock = self.sockets.get::<tcp::Socket>(self.vls_handle);
        sock.is_active() && sock.may_send()
    }

    /// Immediately abort a stalled or timed-out TCP connection and return to listening on port 7700.
    pub fn abort_connection(&mut self) {
        let sock = self.sockets.get_mut::<tcp::Socket>(self.vls_handle);
        sock.abort();
        let _ = sock.listen(VLS_TCP_PORT);
    }

    pub fn ipv4(&self) -> [u8; 4] {
        self.ipv4
    }
}

/// Minimal IEEE 802.3 SMI (MDIO/MDC) helper for LAN8720A PHY link-status polling.
///
/// LAN8720A Basic Status Register (BSR = reg 0x01): bit 2 = Link Status (latched low; read twice).
pub struct Lan8720aPhy {
    phy_addr: u8,
}

impl Lan8720aPhy {
    pub const fn new(phy_addr: u8) -> Self {
        Self { phy_addr }
    }

    pub const fn phy_addr(&self) -> u8 {
        self.phy_addr
    }

    /// Reset LAN8720A and enable 100BASE-TX/10BASE-T auto-negotiation.
    pub fn init(&self, mac: &mut EthernetMAC) {
        // Basic Control Register (reg 0x00): Soft Reset (bit 15)
        mac.smi_write(0x00, 0x8000);
        cortex_m::asm::delay(480 * 50_000);
        // Enable Auto-Negotiation (bit 12) + Restart Auto-Negotiation (bit 9)
        mac.smi_write(0x00, 0x1200);
    }

    /// Check live Ethernet physical link status via SMI Basic Status Register (0x01).
    pub fn is_link_up(&self, mac: &mut EthernetMAC) -> bool {
        let _ = mac.smi_read(0x01);
        let bsr = mac.smi_read(0x01);
        (bsr & (1 << 2)) != 0
    }
}
