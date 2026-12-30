use anyhow::{Result, bail, ensure};
use rustwire_glasswire::{import, inspect, summary};
use std::{env, path::Path, process::ExitCode};

const HELP: &str = "RustWire · GlassWire 离线迁移工具
  rustwire inspect <备份目录或数据库>
  rustwire import <备份目录或数据库> <新历史库.sqlite>
  rustwire summary <历史库.sqlite>
请使用静态备份。主库需配套 stats 文件夹，单独统计分片只能恢复流量。不同备份使用不同输出文件。";

fn run() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let Some(command) = args.first() else {
        println!("{HELP}");
        return Ok(());
    };
    match command.to_str() {
        Some("--help" | "-h") => println!("{HELP}"),
        Some("inspect") if args.len() == 2 => println!("{}", inspect(Path::new(&args[1]))?),
        Some("import") if args.len() == 3 => {
            let result = import(Path::new(&args[1]), Path::new(&args[2]))?;
            println!("{result}");
        }
        Some("summary") if args.len() == 2 => {
            ensure!(args[1] != "-", "需要本地文件");
            println!("{}", summary(Path::new(&args[1]))?);
        }
        _ => bail!("{HELP}"),
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("错误：{e:#}");
            ExitCode::FAILURE
        }
    }
}
