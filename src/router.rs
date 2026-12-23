//! Silent Tern's own SOCKS proxy in front of Tor. The engine sends every connection here with the
//! name of the website, so each one is decided by itself: Tor by default, the normal connection
//! only for an enabled website exception. If anything is unclear the answer is Tor.
//!
//! It also names the Tor route: everything a website loads uses the route of that website, and
//! different websites use different ones, so exits cannot connect the dots.

use std::collections::{HashMap, HashSet};
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use crate::exceptions::{self, Exception};

/// Which Tor route a connection takes.
#[derive(Default)]
struct Routes {
    /// The website in front right now. Hosts that are no website of their own belong to it.
    current: String,
    visited: HashSet<String>,
    /// How often the user asked for a new route.
    turns: HashMap<String, u32>,
}

impl Routes {
    fn name(&self, host: &str) -> String {
        let site = exceptions::website(host);
        if self.visited.contains(&site) || self.current.is_empty() {
            site
        } else {
            self.current.clone()
        }
    }
}

struct Live {
    host: String,
    route: String,
    direct: bool,
    streams: [TcpStream; 2],
}

struct Shared {
    tor_port: u16,
    rules: RwLock<Vec<Exception>>,
    /// Open connections, to end the ones whose route changes.
    live: Mutex<HashMap<u64, Live>>,
    routes: Mutex<Routes>,
}

#[derive(Clone)]
pub struct Router {
    pub port: u16,
    shared: Arc<Shared>,
}

impl Shared {
    fn direct(&self, host: &str) -> bool {
        self.rules.read().is_ok_and(|rules| exceptions::find(&rules, host).is_some())
    }

    /// Uses the new rules at once, also for connections that are already open.
    fn set_rules(&self, rules: Vec<Exception>) {
        if let Ok(mut current) = self.rules.write() {
            *current = rules;
        }
        self.end(|item| item.direct != self.direct(&item.host));
    }

    fn end(&self, which: impl Fn(&Live) -> bool) {
        let live = self.live.lock().unwrap_or_else(|err| err.into_inner());
        for item in live.values().filter(|item| which(item)) {
            for stream in &item.streams {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
    }

    fn routes(&self) -> std::sync::MutexGuard<'_, Routes> {
        self.routes.lock().unwrap_or_else(|err| err.into_inner())
    }

    /// Route name and turn for a host. Tor builds one circuit per different pair.
    fn route(&self, host: &str) -> (String, u32) {
        let routes = self.routes();
        let name = routes.name(host);
        let turn = routes.turns.get(&name).copied().unwrap_or(0);
        (name, turn)
    }
}

impl Router {
    pub fn start(tor_port: u16, rules: Vec<Exception>) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        let shared = Arc::new(Shared { tor_port, rules: RwLock::new(rules), live: Mutex::default(), routes: Mutex::default() });
        let for_thread = shared.clone();
        std::thread::spawn(move || {
            let mut id = 0u64;
            for client in listener.incoming().flatten() {
                id += 1;
                let shared = for_thread.clone();
                let _ = thread(move || {
                    let _ = serve(&shared, id, client);
                    shared.live.lock().unwrap_or_else(|err| err.into_inner()).remove(&id);
                });
            }
        });
        Ok(Self { port, shared })
    }

    pub fn set_rules(&self, rules: Vec<Exception>) {
        self.shared.set_rules(rules);
    }

    /// A page of `host` opens or comes to the front. Has to be called before its first request.
    pub fn visit(&self, host: &str) {
        let site = exceptions::website(host);
        if !site.is_empty() {
            let mut routes = self.shared.routes();
            routes.visited.insert(site.clone());
            routes.current = site;
        }
    }

    /// The website of `host` gets another way through Tor. The others keep theirs.
    pub fn new_route(&self, host: &str) {
        let site = exceptions::website(host);
        *self.shared.routes().turns.entry(site.clone()).or_default() += 1;
        self.shared.end(|item| !item.direct && item.route == site);
    }

    /// Follows changes of the exceptions file, for example from the settings of a normal Tern.
    pub fn watch(&self, dir: PathBuf, changed: impl Fn(Vec<Exception>) + Send + 'static) {
        let shared = self.shared.clone();
        std::thread::spawn(move || {
            let mut last = exceptions::load(&dir);
            loop {
                std::thread::sleep(Duration::from_secs(2));
                let now = exceptions::load(&dir);
                if now != last {
                    shared.set_rules(now.clone());
                    changed(now.clone());
                    last = now;
                }
            }
        });
    }
}

fn thread(run: impl FnOnce() + Send + 'static) -> io::Result<()> {
    std::thread::Builder::new().stack_size(256 * 1024).spawn(run).map(|_| ())
}

/// The normal connection is only for public websites, never for devices in the home network.
fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            !(ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_multicast() || ip.is_broadcast())
                && a != 0
                && !(a == 100 && (64..128).contains(&b))
        }
        IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(ip) => is_public(IpAddr::V4(ip)),
            None => {
                let first = ip.segments()[0];
                !(ip.is_loopback() || ip.is_unspecified() || ip.is_multicast())
                    && first & 0xfe00 != 0xfc00
                    && first & 0xffc0 != 0xfe80
            }
        },
    }
}

fn connect_direct(host: &str, port: u16) -> io::Result<TcpStream> {
    let mut last = io::Error::from(io::ErrorKind::NotFound);
    let addresses: Vec<SocketAddr> = (host, port).to_socket_addrs()?.filter(|addr| is_public(addr.ip())).collect();
    for address in addresses {
        match TcpStream::connect_timeout(&address, Duration::from_secs(10)) {
            Ok(stream) => return Ok(stream),
            Err(err) => last = err,
        }
    }
    Err(last)
}

fn serve(shared: &Shared, id: u64, mut client: TcpStream) -> io::Result<()> {
    client.set_nodelay(true)?;
    client.set_read_timeout(Some(Duration::from_secs(30)))?;
    let mut hello = [0u8; 2];
    client.read_exact(&mut hello)?;
    let mut methods = vec![0u8; hello[1] as usize];
    client.read_exact(&mut methods)?;
    if hello[0] != 5 {
        return Ok(());
    }
    client.write_all(&[5, 0])?;

    // version, command, reserved, address type, address, port
    let mut request = vec![0u8; 4];
    client.read_exact(&mut request)?;
    let more = |client: &mut TcpStream, request: &mut Vec<u8>, count: usize| -> io::Result<Vec<u8>> {
        let mut bytes = vec![0u8; count];
        client.read_exact(&mut bytes)?;
        request.extend(&bytes);
        Ok(bytes)
    };
    // Only names can match an exception. Bare addresses always take Tor.
    let host = match request[3] {
        1 => more(&mut client, &mut request, 4).map(|_| String::new())?,
        4 => more(&mut client, &mut request, 16).map(|_| String::new())?,
        3 => {
            let length = more(&mut client, &mut request, 1)?[0];
            let name = more(&mut client, &mut request, length as usize)?;
            String::from_utf8_lossy(&name).trim_end_matches('.').to_ascii_lowercase()
        }
        _ => return Ok(()),
    };
    let port = more(&mut client, &mut request, 2)?;
    let port = u16::from_be_bytes([port[0], port[1]]);
    let refused = |code: u8| [5, code, 0, 1, 0, 0, 0, 0, 0, 0];
    if request[1] != 1 {
        return client.write_all(&refused(7));
    }

    let direct = shared.direct(&host);
    let (route, turn) = shared.route(&host);
    let remote = if direct {
        match connect_direct(&host, port) {
            Ok(stream) => stream,
            Err(_) => return client.write_all(&refused(4)),
        }
    } else {
        let tor = (Ipv4Addr::LOCALHOST, shared.tor_port);
        let Ok(mut stream) = TcpStream::connect(tor) else {
            return client.write_all(&refused(1));
        };
        stream.set_read_timeout(Some(Duration::from_secs(30)))?;
        // The login has no meaning except that Tor keeps different ones on different routes.
        stream.write_all(&[5, 1, 2])?;
        let mut answer = [0u8; 2];
        stream.read_exact(&mut answer)?;
        if answer != [5, 2] {
            return client.write_all(&refused(1));
        }
        let (name, turn) = (&route.as_bytes()[..route.len().min(255)], format!("turn-{turn}"));
        let mut login = vec![1, name.len() as u8];
        login.extend(name);
        login.push(turn.len() as u8);
        login.extend(turn.as_bytes());
        stream.write_all(&login)?;
        stream.read_exact(&mut answer)?;
        if answer[1] != 0 {
            return client.write_all(&refused(1));
        }
        // Tor answers the browser's own request itself.
        stream.write_all(&request)?;
        stream
    };
    remote.set_nodelay(true)?;
    remote.set_read_timeout(None)?;
    client.set_read_timeout(None)?;

    {
        let mut live = shared.live.lock().unwrap_or_else(|err| err.into_inner());
        // The rules may have changed while the connection was made.
        if shared.direct(&host) != direct {
            return Ok(());
        }
        live.insert(id, Live { host, route, direct, streams: [client.try_clone()?, remote.try_clone()?] });
    }
    if direct {
        client.write_all(&refused(0))?;
    }
    let (mut from_client, mut to_remote) = (client.try_clone()?, remote.try_clone()?);
    thread(move || {
        let _ = io::copy(&mut from_client, &mut to_remote);
        let _ = to_remote.shutdown(Shutdown::Write);
    })?;
    let (mut from_remote, mut to_client) = (remote, client);
    let _ = io::copy(&mut from_remote, &mut to_client);
    let _ = to_client.shutdown(Shutdown::Both);
    let _ = from_remote.shutdown(Shutdown::Both);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    fn ask(port: u16, host: &str) -> u8 {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        stream.write_all(&[5, 1, 0]).unwrap();
        stream.read_exact(&mut [0u8; 2]).unwrap();
        let mut request = vec![5, 1, 0, 3, host.len() as u8];
        request.extend(host.as_bytes());
        request.extend([1, 187]);
        stream.write_all(&request).unwrap();
        let mut answer = [0u8; 10];
        stream.read_exact(&mut answer).unwrap();
        answer[1]
    }

    #[test]
    fn only_exceptions_leave_tor() {
        // A pretend Tor that reports which websites it was asked for.
        let tor = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let tor_port = tor.local_addr().unwrap().port();
        let (sender, asked) = channel();
        std::thread::spawn(move || {
            for mut stream in tor.incoming().flatten() {
                let mut greeting = [0u8; 3];
                stream.read_exact(&mut greeting).unwrap();
                assert_eq!(greeting, [5, 1, 2]);
                stream.write_all(&[5, 2]).unwrap();
                let mut part = |skip: usize| {
                    let mut head = vec![0u8; skip + 1];
                    stream.read_exact(&mut head).unwrap();
                    let mut text = vec![0u8; head[skip] as usize];
                    stream.read_exact(&mut text).unwrap();
                    String::from_utf8(text).unwrap()
                };
                let login = format!("{} {}", part(1), part(0));
                stream.write_all(&[1, 0]).unwrap();
                let mut head = [0u8; 5];
                stream.read_exact(&mut head).unwrap();
                let mut name = vec![0u8; head[4] as usize + 2];
                stream.read_exact(&mut name).unwrap();
                name.truncate(head[4] as usize);
                sender.send((String::from_utf8(name).unwrap(), login)).unwrap();
                stream.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).unwrap();
            }
        });
        // This name never resolves, so the direct route is visible as an error without internet.
        let rule = Exception { domain: "site.invalid".into(), subdomains: true, enabled: true };
        let router = Router::start(tor_port, vec![rule.clone()]).unwrap();

        for host in ["example.com", "evil-site.invalid", "site.invalid.example.com", "invalid"] {
            assert_eq!(ask(router.port, host), 0, "{host}");
            assert_eq!(asked.recv_timeout(Duration::from_secs(5)).unwrap().0, host);
        }
        for host in ["site.invalid", "www.SITE.invalid"] {
            assert_eq!(ask(router.port, host), 4, "{host}");
            assert!(asked.try_recv().is_err(), "{host} reached Tor");
        }
        // Switched off: Tor again, without a restart.
        router.set_rules(vec![Exception { enabled: false, ..rule }]);
        assert_eq!(ask(router.port, "site.invalid"), 0);
        assert_eq!(asked.recv_timeout(Duration::from_secs(5)).unwrap().0, "site.invalid");

        // One route per website, shared with everything it loads.
        let route = |host: &str| {
            assert_eq!(ask(router.port, host), 0);
            asked.recv_timeout(Duration::from_secs(5)).unwrap().1
        };
        router.visit("www.shop.com");
        assert_eq!(route("shop.com"), "shop.com turn-0");
        assert_eq!(route("challenges.cloudflare.com"), "shop.com turn-0");
        router.visit("news.org");
        assert_eq!(route("challenges.cloudflare.com"), "news.org turn-0");
        assert_eq!(route("api.shop.com"), "shop.com turn-0");
        router.new_route("www.shop.com");
        assert_eq!(route("www.shop.com"), "shop.com turn-1");
        assert_eq!(route("news.org"), "news.org turn-0");
    }

    /// With a real Tor: TERN_TEST_TOR=<socks port> cargo test real_tor -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_tor() {
        let tor_port = std::env::var("TERN_TEST_TOR").unwrap().parse().unwrap();
        let router = Router::start(tor_port, Vec::new()).unwrap();
        let exit = |host: &str| {
            let out = std::process::Command::new("curl.exe")
                .args(["-s", "--max-time", "60", "--proxy", &format!("socks5h://127.0.0.1:{}", router.port)])
                .arg(format!("https://{host}/cdn-cgi/trace"))
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&out.stdout).into_owned();
            text.lines().find_map(|line| line.strip_prefix("ip=")).unwrap_or("none").to_string()
        };
        router.visit("www.cloudflare.com");
        let (site, check) = (exit("www.cloudflare.com"), exit("one.one.one.one"));
        println!("website {site}, what it loads {check}");
        assert!(site != "none" && site == check);
        router.new_route("www.cloudflare.com");
        println!("new route {}", exit("www.cloudflare.com"));
    }

    #[test]
    fn a_changed_rule_ends_open_connections() {
        let tor = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let shared = Shared { tor_port: 0, rules: RwLock::default(), live: Mutex::default(), routes: Mutex::default() };
        let near = TcpStream::connect(tor.local_addr().unwrap()).unwrap();
        let (mut far, _) = tor.accept().unwrap();
        let streams = [near.try_clone().unwrap(), near];
        shared.live.lock().unwrap().insert(1, Live { host: "a.com".into(), route: "a.com".into(), direct: true, streams });
        shared.set_rules(Vec::new());
        assert_eq!(far.read(&mut [0u8; 1]).unwrap(), 0);
    }

    #[test]
    fn home_network_is_off_limits() {
        for ip in ["127.0.0.1", "192.168.1.1", "10.0.0.1", "169.254.1.1", "100.64.0.1", "0.0.0.0", "::1", "fd00::1", "fe80::1", "::ffff:10.0.0.1"] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["1.1.1.1", "2606:4700::1111"] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
    }
}
