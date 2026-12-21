//! `nexd`: the Rex NSH server.
//!
//! ```text
//! nexd                 run in the foreground
//! nexd --listen ADDR   listen on ADDR (default 127.0.0.1:0, a free port)
//! nexd --rex-listen EP also accept Rex clients on EP (`unix://PATH` or `HOST:PORT`)
//! nexd --remote-listen ADDR  also admit clients on other machines (Nex for
//!                      iOS) on ADDR, with the remote token
//! nexd remote …        set up access from other machines (see `remote`)
//! nexd --status        say whether a server runs, and where
//! nexd --stop          ask the running server to stop (its programs end)
//! nexd rex …           Nex's `rex` command for Rex plugins (see rex.rs)
//! ```
//!
//! A local client starts it on demand (`--detach-child`) when none runs; it
//! then keeps running after the client quits, so programs keep running too.

use nex_core::client::Connection;
use nex_core::paths;
use nex_core::proto::Request;
use nex_core::server::{self, ServerConfig};

mod rex;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // `nexd rex …`: Nex's `rex` command (see rex.rs).
    if args.first().is_some_and(|a| a == "rex") {
        rex::main(args[1..].to_vec());
    }
    if args.first().is_some_and(|a| a == "remote") {
        return remote(&args[1..]);
    }
    let mut config = ServerConfig::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--listen" => {
                i += 1;
                config.listen = args.get(i).cloned().unwrap_or_else(|| usage());
            }
            "--shell" => {
                i += 1;
                let s = args.get(i).cloned().unwrap_or_else(|| usage());
                config.shell = Some(s.split_whitespace().map(str::to_owned).collect());
            }
            "--rex-listen" => {
                i += 1;
                let endpoint = args.get(i).cloned().unwrap_or_else(|| usage());
                config.rex_listen.push(endpoint);
            }
            "--rex-allow-anonymous" => config.rex_allow_anonymous = true,
            "--remote-listen" => {
                i += 1;
                config.remote_listen.push(args.get(i).cloned().unwrap_or_else(|| usage()));
            }
            "--no-session" => config.initial_session = false,
            "--detach-child" => {}
            "--status" => return status(),
            "--stop" => return stop(),
            "-h" | "--help" => usage(),
            "-V" | "--version" => {
                println!("nexd {}", server::VERSION);
                return;
            }
            other => {
                eprintln!("nexd: unknown argument {other}");
                usage();
            }
        }
        i += 1;
    }
    if let Some(ep) = paths::read_endpoint()
        && std::net::TcpStream::connect(&ep.address).is_ok()
    {
        eprintln!("nexd: a server already runs at {} (pid {})", ep.address, ep.pid);
        std::process::exit(1);
    }
    let handle = match server::start(config) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("nexd: {e}");
            std::process::exit(1);
        }
    };
    eprintln!("nexd {} listening on {}", server::VERSION, handle.address());
    for endpoint in &handle.rex_endpoints {
        eprintln!("nexd rex control listening on {endpoint}");
    }
    handle.wait();
}

fn usage() -> ! {
    eprintln!(
        "usage: nexd [--listen ADDR] [--rex-listen ENDPOINT]... [--rex-allow-anonymous] [--remote-listen ADDR]... [--shell CMD] [--no-session] | remote ... | --status | --stop | --version"
    );
    eprintln!("  --rex-listen takes unix://PATH or HOST:PORT; non-loopback TCP needs --rex-allow-anonymous");
    std::process::exit(2);
}

fn status() {
    match paths::read_endpoint() {
        Some(ep) if std::net::TcpStream::connect(&ep.address).is_ok() => {
            println!("running at {} (pid {}, version {})", ep.address, ep.pid, ep.version);
            for endpoint in &ep.rex_listeners {
                println!("rex control: {endpoint}");
            }
            for address in &ep.remote_listeners {
                println!("remote clients: {address}");
            }
        }
        _ => {
            println!("not running");
            std::process::exit(1);
        }
    }
}

const REMOTE_USAGE: &str = "\
usage: nexd remote                 show access from other machines
       nexd remote enable ADDR...  listen on ADDR (HOST:PORT, such as this
                                   Mac's Tailscale address) for them
       nexd remote disable         stop admitting them
       nexd remote reset-token     refuse the token given out so far, at once

Enabling and disabling take effect when the server starts again (`nexd --stop`;
programs in it end).
The connection is not encrypted: listen only on a private network such as
Tailscale.";

/// `nexd remote …`: access from other machines, kept in `remote.json`.
fn remote(args: &[String]) {
    let fail = |e: std::io::Error| -> ! {
        eprintln!("nexd: {e}");
        std::process::exit(1);
    };
    match args.first().map(String::as_str) {
        None | Some("status") => {}
        Some("enable") => {
            let listen: Vec<String> = args[1..].to_vec();
            if listen.is_empty() || listen.iter().any(|a| a.parse::<std::net::SocketAddr>().is_err() && !a.contains(':')) {
                eprintln!("{REMOTE_USAGE}");
                std::process::exit(2);
            }
            paths::write_remote(&paths::RemoteConfig { listen }).unwrap_or_else(|e| fail(e));
            paths::remote_token().unwrap_or_else(|e| fail(e));
        }
        Some("disable") => paths::write_remote(&paths::RemoteConfig::default()).unwrap_or_else(|e| fail(e)),
        Some("reset-token") => {
            paths::reset_remote_token().unwrap_or_else(|e| fail(e));
        }
        Some("-h" | "--help") => {
            println!("{REMOTE_USAGE}");
            return;
        }
        Some(other) => {
            eprintln!("nexd remote: unknown command {other}\n\n{REMOTE_USAGE}");
            std::process::exit(2);
        }
    }
    let config = paths::read_remote();
    if config.listen.is_empty() {
        println!("Access from other machines is off. Turn it on with `nexd remote enable HOST:PORT`.");
        return;
    }
    let token = paths::remote_token().unwrap_or_else(|e| fail(e));
    let running = paths::read_endpoint().filter(|ep| std::net::TcpStream::connect(&ep.address).is_ok());
    let live = running.as_ref().map(|ep| ep.remote_listeners.clone()).unwrap_or_default();
    for address in &config.listen {
        let state = if live.iter().any(|l| l == address) {
            "listening"
        } else if running.is_some() {
            "after the server starts again"
        } else {
            "when the server starts"
        };
        println!("address: {address} ({state})");
    }
    println!("token:   {token}");
    for address in &config.listen {
        println!("link:    nex://connect?address={address}&token={token}");
    }
}

fn stop() {
    let Some(ep) = paths::read_endpoint() else {
        println!("not running");
        return;
    };
    match Connection::connect(&ep.address, &ep.token, "nexd --stop", |_| {}) {
        Ok(c) => {
            c.request(Request::StopServer);
            std::thread::sleep(std::time::Duration::from_millis(300));
            println!("stopped");
        }
        Err(e) => {
            eprintln!("nexd: {e}");
            std::process::exit(1);
        }
    }
}
