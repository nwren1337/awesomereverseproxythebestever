use anyhow::Result;
use pico_args::Arguments;

const USAGE: &str = r#"ferritectl — control the ferrited proxy

USAGE:
  ferritectl <command> [options]

COMMANDS:
  status                 Show daemon status and basic stats
  reload <FILE>          Validate and hot-reload config from FILE
  drain [--grace <sec>]  Begin graceful drain of new connections
  routes                 Print active routing table
  help                   Show this help

OPTIONS:
  -h, --help             Show this help
  --sock <PATH>          Admin UNIX socket (default: /run/ferrite/ferrited.sock)
  --addr <HOST:PORT>     Admin HTTP address (default: 127.0.0.1:9900)

EXAMPLES:
  ferritectl status
  ferritectl reload /etc/ferrite/config.yaml
  ferritectl drain --grace 30
"#;

#[tokio::main]
async fn main() -> Result<()> {
    // Parse only -h/--help for now; we'll add subcommands next.
    let mut args = Arguments::from_env();
    let help = args.contains(["-h", "--help"])
        || matches!(args.subcommand().unwrap_or(None).as_deref(), Some("help"));

    if help || std::env::args().len() == 1 {
        print!("{USAGE}");
        return Ok(());
    }

    // Placeholder: if user provided anything else, just show help for now.
    eprintln!("Unknown command. See --help.\n");
    print!("{USAGE}");
    Ok(())
}
