use std::process::Output;
use tokio::process::Command;

use anyhow::Result;

pub async fn run_command(args: &[String]) -> Result<Output> {
    let mut command = Command::new(&args[0]);
    command.args(&args[1..]);
    let output = command.output().await?;
    Ok(output)
}
