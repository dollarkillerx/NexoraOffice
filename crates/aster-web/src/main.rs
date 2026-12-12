//! The Aster Office Web server.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use aster_web::http::{Config, PublicUrl, router};
use aster_web::pg::PgStore;
use aster_web::room::Hub;
use aster_web::store::{MemoryStore, Storage};

const HELP: &str = "aster-web: the server of Aster Office Web

Usage: aster-web [options]

  --listen <addr>          where to listen (default 127.0.0.1:8787)
  --static-dir <dir>       serve the client from this folder instead of the one inside the binary
  --allow-origin <origin>  let pages of this origin call the server, such as http://localhost:5173 (repeatable)
  --allow-host <host[:port]>  also answer requests whose Host header is this name (repeatable), for a proxy or a domain.
                           Without it, only the listening address answers: on 127.0.0.1 or [::1] the names localhost, 127.0.0.1
                           and [::1] with the port; on another address that address with the port; on 0.0.0.0 or [::]
                           (the machine's addresses are not known) the loopback names. Other Host names get 403.
  --public-url <url>       the address people reach the server at, such as https://sheets.example.com or
                           http://192.168.1.20:8787: its host is answered, its origin is allowed, an https one makes the
                           session cookie Secure, and the first account then needs the setup code
  --schema <name>          keep the tables in this PostgreSQL schema instead of the default one
  --memory                 keep everything in memory (lost when the server stops): for trying it out
  --help                   this text

The database is PostgreSQL, named by the DATABASE_URL environment variable.";

fn fail(message: &str) -> ! {
    eprintln!("aster-web: {message}");
    std::process::exit(1);
}

struct Options {
    listen: SocketAddr,
    config: Config,
    memory: bool,
    schema: Option<String>,
}

fn options() -> Options {
    let mut listen: SocketAddr = ([127, 0, 0, 1], 8787).into();
    let mut config = Config::default();
    let mut memory = false;
    let mut schema = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = |what: &str| {
            args.next()
                .unwrap_or_else(|| fail(&format!("{arg} needs {what}")))
        };
        match arg.as_str() {
            "--listen" => {
                listen = value("an address such as 127.0.0.1:8787")
                    .parse()
                    .unwrap_or_else(|_| fail("--listen is not an address like 127.0.0.1:8787"));
            }
            "--static-dir" => config.static_dir = Some(PathBuf::from(value("a folder"))),
            "--allow-origin" => config.allow_origins.push(value("an origin")),
            "--allow-host" => config.allow_hosts.push(value("a host name")),
            "--public-url" => {
                let url = value("an address such as https://sheets.example.com");
                config.public_url = Some(PublicUrl::parse(&url).unwrap_or_else(|e| fail(&e)));
            }
            "--memory" => memory = true,
            "--schema" => {
                let name = value("a schema name");
                if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    fail("--schema is letters, digits and _");
                }
                schema = Some(name);
            }
            "--help" | "-h" => {
                println!("{HELP}");
                std::process::exit(0);
            }
            other => fail(&format!("unknown option {other} (see --help)")),
        }
    }
    Options {
        listen,
        config,
        memory,
        schema,
    }
}

#[tokio::main]
async fn main() {
    let options = options();
    let store: Arc<dyn Storage> = if options.memory {
        eprintln!("aster-web: keeping everything in memory; it is lost when the server stops");
        Arc::new(MemoryStore::new())
    } else {
        let Ok(url) = std::env::var("DATABASE_URL") else {
            fail("DATABASE_URL is not set (it names the PostgreSQL database)");
        };
        match PgStore::connect(&url, options.schema.as_deref()).await {
            Ok(store) => Arc::new(store),
            Err(error) => fail(&error.to_string()),
        }
    };
    let hub = Hub::new(store, Duration::from_secs(120));
    let mut config = options.config;
    config.listen = Some(options.listen);
    // Sessions that ran out are removed now and then every hour.
    match hub.sweep_sessions().await {
        Ok(_) => {}
        Err(error) => fail(&error.message),
    }
    let sweeper = hub.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(3600)).await;
            if let Err(error) = sweeper.sweep_sessions().await {
                eprintln!("aster-web: removing old sessions failed: {}", error.message);
            }
        }
    });
    // With no account yet, the code that lets the first one be made.
    match hub.start_setup().await {
        Ok(Some(code)) => {
            let address = config.public_url.as_ref().map_or_else(
                || format!("http://{}", options.listen),
                |u| u.origin.clone(),
            );
            let asked = if config.setup_code_needed() {
                ""
            } else {
                " (the code is only asked for when the server can be reached from other machines)"
            };
            eprintln!(
                "aster-web: there is no account yet. Open {address} and make the first one with the setup code {code}{asked}"
            );
        }
        Ok(None) => {}
        Err(error) => fail(&error.message),
    }
    let app = router(hub, config);
    let listener = match tokio::net::TcpListener::bind(options.listen).await {
        Ok(listener) => listener,
        Err(error) => fail(&format!("cannot listen on {}: {error}", options.listen)),
    };
    println!("aster-web: listening on http://{}", options.listen);
    let served = axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await;
    if let Err(error) = served {
        fail(&format!("the server stopped: {error}"));
    }
}
