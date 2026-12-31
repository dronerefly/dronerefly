//! `dronerefly-server`: shares the libraries of a folder.

use std::error::Error;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use dronerefly_flight_log::TimeZones;
use dronerefly_library::{Readers, Zones};
use dronerefly_library_local::Opening;
use dronerefly_server::{accounts, control, Server, Settings};

/// Shares libraries of flights between several people
#[derive(Parser)]
#[command(version)]
struct Args {
    /// Folder of the server: its accounts, and its libraries in `libraries/`
    #[arg(long, global = true, env = "DRONEREFLY_DATA", default_value = "data")]
    data: PathBuf,
    #[command(subcommand)]
    command: Option<Command>,
    #[command(flatten)]
    serve: Serve,
}

/// The settings given here can't be changed in the pages of the server
#[derive(clap::Args)]
struct Serve {
    /// Where to listen
    #[arg(long, env = "DRONEREFLY_LISTEN", default_value = "127.0.0.1:8080")]
    listen: SocketAddr,
    /// Folder of the web app, as it was built, to serve it at `/`
    #[arg(long, env = "DRONEREFLY_APP")]
    app: Option<PathBuf>,
    /// Name of the server, shown to those who sign in
    #[arg(long, env = "DRONEREFLY_NAME")]
    name: Option<String>,
    /// Address of another web app that may sign in, besides that of the server and
    /// app.dronerefly.com: "https://app.example.com"
    #[arg(long, env = "DRONEREFLY_WEB_APPS", value_delimiter = ',')]
    web_app: Vec<String>,
    /// Key of the DJI API, for encrypted logs that come without keychains
    #[arg(long, env = "DJI_API_KEY", hide_env_values = true)]
    dji_api_key: Option<String>,
}

#[derive(Subcommand)]
enum Command {
    /// The accounts, when the pages can't be used. The server may run.
    #[command(subcommand)]
    Account(AccountCommand),
    /// Copies the accounts and the libraries to a folder of another disk, while the server runs
    Backup {
        /// Where to: the logs already there aren't copied again
        folder: PathBuf,
        /// This library alone, by its name or its folder
        #[arg(long)]
        library: Option<String>,
    },
}

#[derive(Subcommand)]
enum AccountCommand {
    /// Lists the accounts
    List,
    /// Gives a link that chooses a new password
    Reset { name: String },
}

fn main() -> ExitCode {
    let args = Args::parse();
    let done = match &args.command {
        Some(Command::Account(command)) => manage(&args.data, command),
        Some(Command::Backup { folder, library }) => {
            back_up(&args.data, folder, library.as_deref())
        }
        None => serve(&args.data, args.serve),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn manage(data: &std::path::Path, command: &AccountCommand) -> Result<(), Box<dyn Error>> {
    if !data.join("server.db").exists() {
        return Err(format!("no accounts found in {}", data.display()).into());
    }
    let accounts = accounts(data)?;
    match command {
        AccountCommand::List => {
            for account in accounts.all()? {
                let what = match (account.admin, account.blocked) {
                    (_, true) => ", blocked",
                    (true, false) => ", administrator",
                    (false, false) => "",
                };
                println!("{}{what}", account.name);
            }
        }
        AccountCommand::Reset { name } => {
            let found = accounts.by_name(name)?;
            let (account, _) = found.ok_or_else(|| format!("no account named {name}"))?;
            let token = accounts.reset_password(None, &account.id)?;
            println!("Open this page on the server. The link works once and expires in 24 hours:");
            println!("/password/{token}");
        }
    }
    Ok(())
}

fn back_up(
    data: &std::path::Path,
    to: &std::path::Path,
    library: Option<&str>,
) -> Result<(), Box<dyn Error>> {
    let report = control::ask_backup(data, to, library)?;
    let count = |count: usize, one: &str, more: &str| match count {
        1 => format!("1 {one}"),
        count => format!("{count} {more}"),
    };
    println!(
        "{}: {} with {}, {} copied now ({:.1} MB)",
        to.display(),
        count(report.libraries, "library", "libraries"),
        count(report.files, "log", "logs"),
        report.copied,
        report.bytes as f64 / 1e6,
    );
    if report.problems.is_empty() {
        return Ok(());
    }
    for problem in &report.problems {
        eprintln!("{problem}");
    }
    Err("the backup is incomplete".into())
}

fn serve(data: &std::path::Path, args: Serve) -> Result<(), Box<dyn Error>> {
    // An empty variable is one that isn't set
    let said = |text: Option<String>| text.filter(|text| !text.trim().is_empty());
    let web_apps: Vec<String> = args
        .web_app
        .into_iter()
        .filter(|app| !app.is_empty())
        .collect();
    let opening = Opening {
        // The same after each start: a container gets another name
        computer: "a DroneRefly server".into(),
        take: false,
        readers: Readers {
            time_zones: Zones::Here(TimeZones::bundled()),
            // The key is one of the settings
            ..Readers::default()
        },
    };
    let settings = Settings {
        name: said(args.name),
        web_apps: (!web_apps.is_empty()).then_some(web_apps),
        dji_key: said(args.dji_api_key),
        app: args.app.filter(|app| !app.as_os_str().is_empty()),
        ..Settings::default()
    };
    let server = Server::open(data, opening, settings)?;
    server.read_again();
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let listener = tokio::net::TcpListener::bind(args.listen).await?;
            let _control = control::answer(&server, data).await?;
            println!("http://{}/", listener.local_addr()?);
            if let Some(code) = server.setup_code()? {
                println!("To create the first account, open /setup and enter this code: {code}");
            }
            // The libraries are closed once the last calls are answered
            let serving = axum::serve(listener, server.router());
            let stopping = server.clone();
            let stopped = async move {
                asked_to_stop().await;
                stopping.stop();
            };
            serving.with_graceful_shutdown(stopped).await?;
            Ok(())
        })
}

/// Waits for Ctrl+C, or for what stops a container
async fn asked_to_stop() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};

        if let Ok(mut stop) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = stop.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}
