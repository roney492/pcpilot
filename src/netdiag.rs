//! Network questions: why is the internet slow, why will Wi-Fi not connect, which apps are using the network.
//! Everything here only reads: adapter and Wi-Fi state, a few ping packets (to the router and to 1.1.1.1 or 8.8.8.8), one
//! name lookup, and the connection table. No admin rights and no helper programs.
use crate::actions::{friendly_name, running_programs};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::net::{Ipv4Addr, ToSocketAddrs};
use std::time::Duration;

// ---------- adapters ----------

#[derive(Clone, Debug)]
struct Adapter {
    name: String,
    description: String,
    index: u32,
    wifi: bool,
    up: bool,
    ip: Option<Ipv4Addr>,
    gateway: Option<Ipv4Addr>,
    dns: Vec<Ipv4Addr>,
    link_bps: u64,
}

fn v4(sa: *const windows::Win32::Networking::WinSock::SOCKADDR) -> Option<Ipv4Addr> {
    use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
    if sa.is_null() || unsafe { (*sa).sa_family } != AF_INET {
        return None;
    }
    let sin = unsafe { &*(sa as *const SOCKADDR_IN) };
    Some(Ipv4Addr::from(unsafe { sin.sin_addr.S_un.S_addr }.to_ne_bytes()))
}

/// Every adapter Windows lists, with its first IPv4 address, gateway and DNS servers.
fn adapters() -> Vec<Adapter> {
    use windows::Win32::NetworkManagement::IpHelper::{GAA_FLAG_INCLUDE_GATEWAYS, GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH};
    use windows::Win32::Networking::WinSock::AF_UNSPEC;
    let mut size = 32 * 1024u32;
    let mut buf: Vec<u64> = vec![];
    for _ in 0..3 {
        buf = vec![0u64; (size as usize).div_ceil(8)];
        let r = unsafe { GetAdaptersAddresses(AF_UNSPEC.0 as u32, GAA_FLAG_INCLUDE_GATEWAYS, None, Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH), &mut size) };
        if r == 0 {
            break;
        }
        if r != 111 {
            return vec![]; // not "buffer too small"
        }
    }
    let mut out = vec![];
    let mut cur = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
    while !cur.is_null() {
        let a = unsafe { &*cur };
        let text = |p: windows::core::PWSTR| if p.is_null() { String::new() } else { unsafe { p.to_string() }.unwrap_or_default() };
        let (mut ip, mut gateway, mut dns) = (None, None, vec![]);
        let mut u = a.FirstUnicastAddress;
        while !u.is_null() {
            let ua = unsafe { &*u };
            if ip.is_none() {
                ip = v4(ua.Address.lpSockaddr);
            }
            u = ua.Next;
        }
        let mut g = a.FirstGatewayAddress;
        while !g.is_null() {
            let ga = unsafe { &*g };
            if gateway.is_none() {
                gateway = v4(ga.Address.lpSockaddr);
            }
            g = ga.Next;
        }
        let mut d = a.FirstDnsServerAddress;
        while !d.is_null() {
            let da = unsafe { &*d };
            if let Some(ip4) = v4(da.Address.lpSockaddr) {
                dns.push(ip4);
            }
            d = da.Next;
        }
        // 6 Ethernet, 71 Wi-Fi, 243/244 mobile broadband; skip loopback (24), tunnels (131, 23) and the like
        if matches!(a.IfType, 6 | 71 | 243 | 244) {
            out.push(Adapter {
                name: text(a.FriendlyName),
                description: text(a.Description),
                index: unsafe { a.Anonymous1.Anonymous.IfIndex },
                wifi: a.IfType == 71,
                up: a.OperStatus.0 == 1,
                ip,
                gateway,
                dns,
                link_bps: a.ReceiveLinkSpeed.min(a.TransmitLinkSpeed),
            });
        }
        cur = a.Next;
    }
    out
}

fn virtual_adapter(a: &Adapter) -> bool {
    let d = a.description.to_lowercase() + &a.name.to_lowercase();
    ["virtual", "vmware", "vethernet", "hyper-v", "vpn", "tap-", "wintun", "loopback", "bluetooth", "wsl"].iter().any(|k| d.contains(k))
}

/// The adapter that carries the internet: up, with a gateway, real hardware first.
fn primary(list: &[Adapter]) -> Option<&Adapter> {
    list.iter().filter(|a| a.up && a.gateway.is_some() && !virtual_adapter(a)).max_by_key(|a| a.link_bps).or_else(|| list.iter().find(|a| a.up && a.gateway.is_some()))
}

fn octets(index: u32) -> Option<(u64, u64)> {
    use windows::Win32::NetworkManagement::IpHelper::{GetIfEntry2, MIB_IF_ROW2};
    let mut row = MIB_IF_ROW2 { InterfaceIndex: index, ..Default::default() };
    (unsafe { GetIfEntry2(&mut row) }.0 == 0).then_some((row.InOctets, row.OutOctets))
}

/// (down, up) in bytes per second over about a second, for one adapter.
fn throughput(index: u32) -> Option<(f64, f64)> {
    let (a, t0) = (octets(index)?, std::time::Instant::now());
    std::thread::sleep(Duration::from_millis(900));
    let (b, secs) = (octets(index)?, t0.elapsed().as_secs_f64().max(0.1));
    Some((b.0.saturating_sub(a.0) as f64 / secs, b.1.saturating_sub(a.1) as f64 / secs))
}

// ---------- Wi-Fi ----------

#[derive(Clone, Debug, Default)]
struct Wifi {
    present: bool,
    radio_on: Option<bool>,
    /// "connected", "disconnected", "connecting" (associating, authenticating, discovering), "not ready"
    state: &'static str,
    ssid: Option<String>,
    signal: Option<u32>,
    rate_mbps: Option<u32>,
    saved: usize,
    nearby: usize,
}

#[allow(non_upper_case_globals)] // Windows names these constants in lower case
fn wifi() -> Wifi {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::NetworkManagement::WiFi::*;
    let mut w = Wifi { state: "not ready", ..Default::default() };
    unsafe {
        let (mut ver, mut h) = (0u32, HANDLE::default());
        if WlanOpenHandle(2, None, &mut ver, &mut h) != 0 {
            return w; // the WLAN service is not running: there is no Wi-Fi to ask
        }
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        if WlanEnumInterfaces(h, None, &mut list) == 0 && !list.is_null() {
            if (*list).dwNumberOfItems > 0 {
                let info = &(*list).InterfaceInfo[0];
                let guid = info.InterfaceGuid;
                w.present = true;
                w.state = match info.isState {
                    wlan_interface_state_connected => "connected",
                    wlan_interface_state_disconnected | wlan_interface_state_disconnecting => "disconnected",
                    wlan_interface_state_associating | wlan_interface_state_discovering | wlan_interface_state_authenticating => "connecting",
                    _ => "not ready",
                };
                // the radio: on or off in software (airplane mode, the Wi-Fi switch) or by the hardware key
                let (mut size, mut data) = (0u32, std::ptr::null_mut());
                if WlanQueryInterface(h, &guid, wlan_intf_opcode_radio_state, None, &mut size, &mut data, None) == 0 && !data.is_null() {
                    let rs = &*(data as *const WLAN_RADIO_STATE);
                    if rs.dwNumberOfPhys > 0 {
                        let p = &rs.PhyRadioState[0];
                        w.radio_on = Some(p.dot11SoftwareRadioState == dot11_radio_state_on && p.dot11HardwareRadioState == dot11_radio_state_on);
                    }
                    WlanFreeMemory(data);
                }
                if w.state == "connected" {
                    let (mut size, mut data) = (0u32, std::ptr::null_mut());
                    if WlanQueryInterface(h, &guid, wlan_intf_opcode_current_connection, None, &mut size, &mut data, None) == 0 && !data.is_null() {
                        let c = &*(data as *const WLAN_CONNECTION_ATTRIBUTES);
                        let a = &c.wlanAssociationAttributes;
                        let n = (a.dot11Ssid.uSSIDLength as usize).min(32);
                        w.ssid = Some(String::from_utf8_lossy(&a.dot11Ssid.ucSSID[..n]).to_string());
                        w.signal = Some(a.wlanSignalQuality);
                        w.rate_mbps = Some(a.ulRxRate.min(a.ulTxRate) / 1000);
                        WlanFreeMemory(data);
                    }
                }
                let mut profiles: *mut WLAN_PROFILE_INFO_LIST = std::ptr::null_mut();
                if WlanGetProfileList(h, &guid, None, &mut profiles) == 0 && !profiles.is_null() {
                    w.saved = (*profiles).dwNumberOfItems as usize;
                    WlanFreeMemory(profiles as *const _);
                }
                let mut nets: *mut WLAN_AVAILABLE_NETWORK_LIST = std::ptr::null_mut();
                if WlanGetAvailableNetworkList(h, &guid, 0, None, &mut nets) == 0 && !nets.is_null() {
                    w.nearby = (*nets).dwNumberOfItems as usize;
                    WlanFreeMemory(nets as *const _);
                }
            }
            WlanFreeMemory(list as *const _);
        }
        WlanCloseHandle(h, None);
    }
    w
}

// ---------- pings and names ----------

#[derive(Clone, Copy, Debug, Default)]
struct Ping {
    sent: u32,
    got: u32,
    avg_ms: f64,
}

fn ping(addr: Ipv4Addr, count: u32) -> Ping {
    use windows::Win32::NetworkManagement::IpHelper::{ICMP_ECHO_REPLY, IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho};
    let mut p = Ping { sent: count, ..Default::default() };
    let Ok(h) = (unsafe { IcmpCreateFile() }) else { return p };
    let data = [0x61u8; 32];
    let once = || -> Option<u32> {
        let mut reply = vec![0u8; std::mem::size_of::<ICMP_ECHO_REPLY>() + data.len() + 16];
        let n = unsafe { IcmpSendEcho(h, u32::from_ne_bytes(addr.octets()), data.as_ptr() as *const _, data.len() as u16, None, reply.as_mut_ptr() as *mut _, reply.len() as u32, 1000) };
        let r = unsafe { &*(reply.as_ptr() as *const ICMP_ECHO_REPLY) };
        (n > 0 && r.Status == 0).then_some(r.RoundTripTime)
    };
    // The first packet after a quiet moment wakes the Wi-Fi radio and finds the router's address, which can take half a
    // second. That says nothing about the connection, so it is sent first and not counted.
    let _ = once();
    let mut times = vec![];
    for _ in 0..count {
        if let Some(ms) = once() {
            times.push(ms);
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    let _ = unsafe { IcmpCloseHandle(h) };
    p.got = times.len() as u32;
    if !times.is_empty() {
        times.sort_unstable();
        p.avg_ms = times[times.len() / 2] as f64; // the middle one: a single slow packet does not decide the answer
    }
    p
}

/// Can a well-known name be turned into an address? (This sends one lookup to the DNS server Windows uses.)
fn dns_works() -> bool {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send("www.microsoft.com:443".to_socket_addrs().map(|mut a| a.next().is_some()).unwrap_or(false));
    });
    rx.recv_timeout(Duration::from_secs(4)).unwrap_or(false)
}

// ---------- the diagnosis ----------

fn mbps(bytes_per_sec: f64) -> f64 {
    bytes_per_sec * 8.0 / 1.0e6
}

fn speed_words(bytes_per_sec: f64) -> String {
    let m = mbps(bytes_per_sec);
    if m < 0.1 { "almost nothing".into() } else if m < 10.0 { format!("{m:.1} Mbps") } else { format!("{m:.0} Mbps") }
}

fn link_words(bps: u64) -> String {
    let m = bps as f64 / 1.0e6;
    if m >= 1000.0 { format!("{:.1} Gbps", m / 1000.0) } else { format!("{m:.0} Mbps") }
}

/// "Why is my internet slow", "is my internet working", "why will Wi-Fi not connect": plain words, then the facts.
pub fn diagnose() -> (String, Value) {
    let list = adapters();
    let wf = wifi();
    let main = primary(&list).cloned();
    let wifi_adapter = list.iter().find(|a| a.wifi).cloned();

    // Wi-Fi first: most "will not connect" questions end here
    let wifi_fix = |cause: String, advice: &str, verdict: &str, extra: Value| -> (String, Value) {
        let mut j = json!({"connected": false, "verdict": verdict, "headline": format!("{cause} {advice}"), "wifi_present": wf.present, "wifi_state": wf.state, "wifi_saved": wf.saved, "wifi_nearby": wf.nearby});
        if let (Some(o), Some(e)) = (j.as_object_mut(), extra.as_object()) {
            o.extend(e.clone());
        }
        (format!("{cause} {advice}"), j)
    };
    if main.is_none() {
        let cable = list.iter().any(|a| !a.wifi && a.up);
        if !wf.present && wifi_adapter.is_none() {
            return wifi_fix(
                if list.is_empty() { "This PC is not connected to any network, and Windows lists no network adapter.".into() } else { "This PC is not connected to any network, and it has no Wi-Fi adapter that Windows can see.".into() },
                "Plug in a network cable, or check in Device Manager that the Wi-Fi adapter is enabled.",
                "no_adapter",
                json!({}),
            );
        }
        if wf.radio_on == Some(false) || wifi_adapter.as_ref().is_some_and(|a| !a.up) && wf.state == "not ready" {
            return wifi_fix(
                "Wi-Fi is switched off on this PC.".into(),
                "Turn it on from the network icon in the taskbar, check that Airplane mode is off, and look for a Wi-Fi key or switch on the laptop.",
                "wifi_off",
                json!({"radio_on": wf.radio_on}),
            );
        }
        if wf.state == "connecting" {
            return wifi_fix(
                "Wi-Fi is trying to connect right now.".into(),
                "If this goes on for more than a minute, the password may have changed: forget the network in Windows Settings and add it again.",
                "wifi_connecting",
                json!({}),
            );
        }
        if wf.present && wf.state != "connected" {
            let seen = if wf.nearby == 0 { "Windows sees no Wi-Fi networks nearby, so the router may be off or out of range.".to_string() } else { format!("Windows sees {} network{} nearby and has {} saved.", wf.nearby, if wf.nearby == 1 { "" } else { "s" }, wf.saved) };
            return wifi_fix(
                format!("Wi-Fi is on but not connected to any network. {seen}"),
                "Try joining your network from the taskbar. If it keeps failing, forget it in Windows Settings and add it again with the password, then restart the router.",
                "wifi_disconnected",
                json!({}),
            );
        }
        if cable {
            return wifi_fix("A network cable is plugged in but there is no usable connection.".into(), "Check the cable and the router lights, then restart the router.", "no_address", json!({}));
        }
        return wifi_fix("This PC is not connected to any network.".into(), "Plug in a cable or connect to Wi-Fi from the taskbar.", "no_adapter", json!({}));
    }
    let a = main.unwrap();
    let kind = if a.wifi { "Wi-Fi" } else { "a cable" };
    let on = if a.wifi { wf.ssid.as_ref().map_or("Wi-Fi".to_string(), |s| format!("Wi-Fi \"{s}\"")) } else { format!("Ethernet ({})", a.name) };
    let apipa = a.ip.is_some_and(|ip| ip.octets()[0] == 169 && ip.octets()[1] == 254);

    // the checks run side by side so a dead connection costs a few seconds, not a minute
    let gw = a.gateway;
    let (t_router, t_net, t_dns, t_rate) = (
        std::thread::spawn(move || gw.map(|g| ping(g, 6))),
        std::thread::spawn(|| {
            let p = ping(Ipv4Addr::new(1, 1, 1, 1), 6);
            if p.got == 0 { ping(Ipv4Addr::new(8, 8, 8, 8), 6) } else { p }
        }),
        std::thread::spawn(dns_works),
        {
            let idx = a.index;
            std::thread::spawn(move || throughput(idx))
        },
    );
    let router = t_router.join().ok().flatten().unwrap_or_default();
    let net = t_net.join().unwrap_or_default();
    let dns_ok = t_dns.join().unwrap_or(false);
    let rate = t_rate.join().ok().flatten();
    let (down, up) = rate.unwrap_or((0.0, 0.0));
    let loss = |p: &Ping| if p.sent == 0 { 0.0 } else { 100.0 * (p.sent - p.got) as f64 / p.sent as f64 };
    let signal = wf.signal.filter(|_| a.wifi);

    let line = |first: String| -> String {
        let mut conn = format!("You are connected through {on}");
        let mut bits = vec![];
        if let Some(sg) = signal {
            bits.push(format!("signal {sg}%"));
        }
        if a.link_bps > 0 {
            bits.push(format!("link speed {}", link_words(if a.wifi { wf.rate_mbps.map_or(a.link_bps, |m| m as u64 * 1_000_000) } else { a.link_bps })));
        }
        if !bits.is_empty() {
            conn += &format!(" ({})", bits.join(", "));
        }
        let mut s = format!("{first} {conn}.");
        match (router.got > 0, net.got > 0) {
            (true, true) => s += &format!(" The router answers in {:.0} ms and the internet in {:.0} ms{}.", router.avg_ms, net.avg_ms, if loss(&net) > 0.0 { format!(", with {:.0}% of test packets lost", loss(&net)) } else { String::new() }),
            (true, false) => s += &format!(" The router answers in {:.0} ms, but the internet does not answer.", router.avg_ms),
            (false, true) => s += &format!(" The internet answers in {:.0} ms.", net.avg_ms),
            (false, false) => {}
        }
        s += &format!(" Right now this PC is downloading {} and uploading {}.", speed_words(down), speed_words(up));
        s
    };

    let (verdict, head) = if apipa {
        ("no_address", format!("{kind} is connected, but the router never gave this PC an address, so nothing can get through. Restart the router, then turn Wi-Fi off and on (or unplug and replug the cable)."))
    } else if gw.is_some() && router.got == 0 {
        ("no_router", "This PC is connected but cannot reach your router at all. Restart the router; if you are on Wi-Fi, move closer to it.".to_string())
    } else if net.got == 0 && !dns_ok {
        ("no_internet", "Your router answers, but the internet does not: nothing gets past it. Restart the router and the modem. If it stays down, your internet provider has a problem, and their status page or a phone call will tell you.".to_string())
    } else if net.got > 0 && !dns_ok {
        ("no_dns", "The connection works, but web addresses cannot be looked up, so sites will not open by name. Restart the router, or change the DNS server to 1.1.1.1 in the adapter settings.".to_string())
    } else if net.got == 0 && dns_ok {
        ("no_ping", "Web addresses resolve, but test packets to the internet get no answer. That can be a firewall or a network that blocks pings, so it may be fine; try opening a website to check.".to_string())
    } else if loss(&net) >= 30.0 || loss(&router) >= 30.0 {
        ("unstable", if a.wifi && signal.is_some_and(|s| s < 50) { "The connection keeps dropping packets, and the Wi-Fi signal is weak. Move closer to the router, or use a cable.".to_string() } else { "The connection keeps dropping packets, which makes the internet slow and jumpy. Restart the router; if it continues, try another device to see whether it is the connection or this PC.".to_string() })
    } else if a.wifi && signal.is_some_and(|s| s < 40) {
        ("weak_wifi", "The Wi-Fi signal is weak, which is the most likely reason for a slow connection. Move closer to the router or use a cable.".to_string())
    } else if router.got > 0 && router.avg_ms > 40.0 {
        ("slow_local", format!("The slow part is between this PC and your router (it takes {:.0} ms to answer, a healthy home network takes under 10). {}", router.avg_ms, if a.wifi { "Move closer, switch to the 5 GHz network if you have one, or use a cable." } else { "Check the cable and the router." }))
    } else if net.avg_ms > 150.0 {
        ("slow_internet", format!("Your router is fine, but the internet side is slow ({:.0} ms to reach it). That points to your internet provider, or to a busy line. Restart the modem; if it keeps up, ask the provider.", net.avg_ms))
    } else if mbps(down) > 50.0 || mbps(up) > 20.0 {
        ("busy", "The connection itself looks healthy, but something on this PC is using most of it right now. Ask me which apps use the network.".to_string())
    } else {
        ("ok", "Your internet looks healthy.".to_string())
    };

    let text = line(head.clone());
    let j = json!({
        "connected": true,
        "verdict": verdict,
        "headline": head, // the plain-words part; the numbers after it are shown as the coloured card
        "type": if a.wifi { "wifi" } else { "ethernet" },
        "adapter": a.name,
        "ssid": wf.ssid.clone().filter(|_| a.wifi),
        "signal_percent": signal,
        "link_mbps": if a.wifi { wf.rate_mbps.map(|m| m as u64).unwrap_or(a.link_bps / 1_000_000) } else { a.link_bps / 1_000_000 },
        "ip": a.ip.map(|i| i.to_string()),
        "gateway": a.gateway.map(|i| i.to_string()),
        "dns_servers": a.dns.iter().map(|d| d.to_string()).collect::<Vec<_>>(),
        "router_ms": (router.got > 0).then_some(router.avg_ms),
        "router_loss_percent": loss(&router),
        "internet_ms": (net.got > 0).then_some(net.avg_ms),
        "internet_loss_percent": loss(&net),
        "dns_ok": dns_ok,
        "down_mbps": mbps(down),
        "up_mbps": mbps(up),
    });
    (text, j)
}

// ---------- which apps use the network ----------

/// Process id and name for every process with an established connection to an address outside this home or office network.
fn connected_programs() -> HashMap<u32, u32> {
    use windows::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_ALL};
    use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};
    let mut per_pid: HashMap<u32, u32> = HashMap::new();
    let table = |family: u32| -> Vec<u64> {
        let mut size = 0u32;
        unsafe { GetExtendedTcpTable(None, &mut size, false, family, TCP_TABLE_OWNER_PID_ALL, 0) };
        let mut buf = vec![0u64; (size as usize).div_ceil(8) + 64];
        let mut size = (buf.len() * 8) as u32;
        let r = unsafe { GetExtendedTcpTable(Some(buf.as_mut_ptr() as *mut _), &mut size, false, family, TCP_TABLE_OWNER_PID_ALL, 0) };
        if r == 0 { buf } else { vec![] }
    };
    let b4 = table(AF_INET.0 as u32);
    if !b4.is_empty() {
        let t = b4.as_ptr() as *const MIB_TCPTABLE_OWNER_PID;
        let rows = unsafe { std::slice::from_raw_parts(&(*t).table as *const MIB_TCPROW_OWNER_PID, (*t).dwNumEntries as usize) };
        for r in rows {
            let ip = Ipv4Addr::from(r.dwRemoteAddr.to_ne_bytes());
            let outside = !(ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_unspecified() || ip.is_broadcast());
            if r.dwState == 5 && outside {
                *per_pid.entry(r.dwOwningPid).or_default() += 1;
            }
        }
    }
    let b6 = table(AF_INET6.0 as u32);
    if !b6.is_empty() {
        let t = b6.as_ptr() as *const MIB_TCP6TABLE_OWNER_PID;
        let rows = unsafe { std::slice::from_raw_parts(&(*t).table as *const MIB_TCP6ROW_OWNER_PID, (*t).dwNumEntries as usize) };
        for r in rows {
            let ip = std::net::Ipv6Addr::from(r.ucRemoteAddr);
            let seg = ip.segments()[0];
            let outside = !(ip.is_loopback() || ip.is_unspecified() || (seg & 0xffc0) == 0xfe80 || (seg & 0xfe00) == 0xfc00);
            if r.dwState == 5 && outside {
                *per_pid.entry(r.dwOwningPid).or_default() += 1;
            }
        }
    }
    per_pid
}

/// File reads and writes per second for each process id (about a second apart). Windows does not count network traffic in
/// these, but a program that downloads to disk or uploads a file shows up in them at about the speed of its transfer.
fn file_activity() -> HashMap<u32, f64> {
    use windows::Win32::System::Performance::*;
    use windows::core::w;
    let mut out: HashMap<u32, f64> = HashMap::new();
    unsafe {
        let mut q = PDH_HQUERY::default();
        if PdhOpenQueryW(None, 0, &mut q) != 0 {
            return out;
        }
        let (mut c_id, mut c_r, mut c_w) = (PDH_HCOUNTER::default(), PDH_HCOUNTER::default(), PDH_HCOUNTER::default());
        let ok = PdhAddEnglishCounterW(q, w!("\\Process(*)\\ID Process"), 0, &mut c_id) == 0
            && PdhAddEnglishCounterW(q, w!("\\Process(*)\\IO Read Bytes/sec"), 0, &mut c_r) == 0
            && PdhAddEnglishCounterW(q, w!("\\Process(*)\\IO Write Bytes/sec"), 0, &mut c_w) == 0
            && PdhCollectQueryData(q) == 0;
        if ok {
            std::thread::sleep(Duration::from_millis(900));
            if PdhCollectQueryData(q) == 0 {
                let read = |c: PDH_HCOUNTER| -> HashMap<String, f64> {
                    let (mut size, mut count) = (0u32, 0u32);
                    let mut m = HashMap::new();
                    PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut size, &mut count, None);
                    if size == 0 {
                        return m;
                    }
                    let mut buf = vec![0u64; (size as usize).div_ceil(8)];
                    let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
                    if PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut size, &mut count, Some(items)) == 0 {
                        for it in std::slice::from_raw_parts(items, count as usize) {
                            m.insert(it.szName.to_string().unwrap_or_default(), it.FmtValue.Anonymous.doubleValue);
                        }
                    }
                    m
                };
                let (ids, reads, writes) = (read(c_id), read(c_r), read(c_w));
                for (inst, id) in ids {
                    let r = reads.get(&inst).copied().unwrap_or(0.0);
                    let wr = writes.get(&inst).copied().unwrap_or(0.0);
                    out.insert(id as u32, r.max(wr).max(0.0));
                }
            }
        }
        PdhCloseQuery(q);
    }
    out
}

fn list_words(items: &[String]) -> String {
    match items.len() {
        0 => String::new(),
        1 => items[0].clone(),
        k => format!("{} and {}", items[..k - 1].join(", "), items[k - 1]),
    }
}

/// "Which apps are using the internet / hogging bandwidth". Windows gives a normal program no per-app network speed (that
/// needs administrator rights), so this ranks the apps that hold internet connections by how much file activity they have
/// (a download being saved or a file being uploaded runs at about the speed of the transfer), then by connections.
pub fn top_apps(count: Option<u32>) -> (String, Value) {
    let n = count.unwrap_or(5).clamp(1, 10) as usize;
    let list = adapters();
    let rate_thread = primary(&list).map(|a| a.index).map(|i| std::thread::spawn(move || throughput(i)));
    let conns = connected_programs();
    let io = file_activity();
    let (down, up) = rate_thread.and_then(|t| t.join().ok().flatten()).unwrap_or((0.0, 0.0));

    let mut groups: HashMap<String, (u32, f64, u32)> = HashMap::new(); // name -> (connections, activity, processes)
    for (pid, name) in running_programs() {
        if let Some(c) = conns.get(&pid) {
            let g = groups.entry(name).or_default();
            g.0 += c;
            g.1 += io.get(&pid).copied().unwrap_or(0.0);
            g.2 += 1;
        }
    }
    let mut rows: Vec<(String, u32, f64, String)> = groups.into_iter().map(|(k, v)| (friendly_name(&k), v.0, v.1, k)).collect();
    rows.sort_by(|a, b| {
        let (ba, bb) = (a.2 > 100_000.0, b.2 > 100_000.0);
        bb.cmp(&ba).then(b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal)).then(b.1.cmp(&a.1))
    });
    rows.truncate(n);
    let busy = mbps(down) > 1.0 || mbps(up) > 1.0;
    let items: Vec<String> = rows
        .iter()
        .map(|(name, c, act, _)| {
            let conn = format!("{c} connection{}", if *c == 1 { "" } else { "s" });
            if *act > 100_000.0 { format!("{name} (about {:.1} MB/s of file activity, {conn})", act / 1.0e6) } else { format!("{name} ({conn})") }
        })
        .collect();
    let total = format!("Right now this PC is downloading {} and uploading {}.", speed_words(down), speed_words(up));
    let text = if items.is_empty() {
        format!("{total} No app has an open connection to the internet at the moment.")
    } else if !busy {
        format!("{total} The network is quiet. These apps have connections open: {}.", list_words(&items))
    } else {
        format!(
            "{total} Windows does not give a normal program the speed of each app (that needs administrator rights), so this is an estimate from open connections and file activity. The likely busiest apps are {}.",
            list_words(&items)
        )
    };
    let top: Vec<Value> = rows.iter().map(|(n, c, a, p)| json!({"name": n, "process": p, "connections": c, "file_bytes_per_sec": a.round()})).collect();
    (text, json!({"down_mbps": mbps(down), "up_mbps": mbps(up), "estimate": true, "top": top}))
}

