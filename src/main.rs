use anyhow::Result;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream},
};
use tokio_util::sync::CancellationToken;

use crate::{
    constants::{BRIDGE_IP, BRIDGE_NAME, CONTROL_SOCKET},
    manager::VMManager,
};

mod constants;
mod host;
mod manager;
mod util;
mod vm;

async fn stop_vm() -> Result<()> {
    let mut stream = UnixStream::connect(CONTROL_SOCKET).await?;

    stream.write_all(b"stop").await?;

    Ok(())
}

async fn launch_vm() -> Result<()> {
    let mut stream = UnixStream::connect(CONTROL_SOCKET).await?;

    stream.write_all(b"launch").await?;

    let mut buf = [0; 256];
    let n = stream.read(&mut buf).await?;
    let response = String::from_utf8_lossy(&buf[..n]).trim().to_string();

    if response.starts_with("ERROR") {
        anyhow::bail!("{}", response);
    }

    // Response format: "OK <vm_id>"
    if let Some(vm_id_str) = response.strip_prefix("OK ") {
        let vm_id: usize = vm_id_str.parse()?;
        println!("VM launched with ID: {}", vm_id);
        println!();
        println!("To attach to the VM console, run:");
        println!("  make attach {}", vm_id);
        println!();
    } else {
        anyhow::bail!("Unexpected response: {}", response);
    }

    Ok(())
}

async fn attach_vm(vm_id: usize) -> Result<()> {
    let mut stream = UnixStream::connect(CONTROL_SOCKET).await?;

    let msg = format!("attach {}", vm_id);
    stream.write_all(msg.as_bytes()).await?;

    let mut buf = [0; 256];
    let n = stream.read(&mut buf).await?;
    let socket_path = String::from_utf8_lossy(&buf[..n]).trim().to_string();

    if socket_path.starts_with("ERROR") {
        anyhow::bail!("{}", socket_path);
    }

    println!("Attaching to VM {} at {}", vm_id, socket_path);
    println!("Use Ctrl+C to detach (may take a moment)");

    // exec socat with the proper terminal settings
    let status = std::process::Command::new("sh")
        .arg("-c")
        .arg(format!(
            "stty raw -echo -isig; trap 'stty sane' EXIT; socat - 'UNIX-CONNECT:{}'",
            socket_path
        ))
        .status()?;

    if !status.success() {
        anyhow::bail!("socat failed");
    }

    Ok(())
}

#[tokio::main]
async fn main() {
    let args = std::env::args().collect::<Vec<String>>();

    if args.len() < 2 {
        println!("Usage: {} [start|stop|launch|attach <vm_id>]", args[0]);
        std::process::exit(1);
    }

    let cmd = args[1].as_str();

    match cmd {
        "stop" => {
            println!("Stopping VM manager");
            stop_vm().await.unwrap();
        }
        "launch" => {
            launch_vm().await.unwrap();
        }
        "attach" => {
            if args.len() < 3 {
                println!("Usage: {} attach <vm_id>", args[0]);
                std::process::exit(1);
            }
            let vm_id: usize = args[2].parse().unwrap_or_else(|_| {
                println!("Invalid VM ID: {}", args[2]);
                std::process::exit(1);
            });
            attach_vm(vm_id).await.unwrap();
        }
        "start" => {
            println!("Starting VM manager");

            host::setup_bridge_and_nat().await.unwrap();

            // Create the control socket first
            let _ = tokio::fs::remove_file(CONTROL_SOCKET).await;
            let listener = UnixListener::bind(CONTROL_SOCKET).unwrap();
            let root_token = CancellationToken::new();

            let mut manager = VMManager::new(
                BRIDGE_IP.to_string(),
                BRIDGE_NAME.to_string(),
                root_token.clone(),
            );

            println!("VM manager started. Use 'launch' to create VMs.");

            // Wait for stop signal via socket
            loop {
                match listener.accept().await {
                    Ok((mut stream, _)) => {
                        let mut buf = [0; 256];
                        if let Ok(n) = stream.read(&mut buf).await {
                            let buf_str = String::from_utf8_lossy(&buf[..n]);
                            println!("Received control signal: {}, {}", buf_str, buf_str.len());
                            let parts: Vec<&str> = buf_str.trim().split_whitespace().collect();

                            match parts.get(0).map(|s| *s) {
                                Some("stop") => {
                                    println!("Received stop signal");
                                    break;
                                }
                                Some("attach") => {
                                    let vm_id: usize = parts.get(1)
                                        .and_then(|s| s.parse().ok())
                                        .unwrap_or(0);

                                    let response = manager.get_serial_socket(vm_id);
                                    let _ = stream.write_all(response.as_bytes()).await;
                                }
                                Some("launch") => {
                                    match manager.launch_vm().await {
                                        Ok(vm_id) => {
                                            println!("Launched VM with ID: {}", vm_id);
                                            let response = format!("OK {}", vm_id);
                                            let _ = stream.write_all(response.as_bytes()).await;
                                        }
                                        Err(e) => {
                                            eprintln!("Failed to launch VM: {}", e);
                                            let response = format!("ERROR: {}", e);
                                            let _ = stream.write_all(response.as_bytes()).await;
                                        }
                                    }
                                }
                                _ => {
                                    println!("Unknown command: {}", buf_str.trim());
                                }
                            }
                        }
                    }
                    Err(_) => break,
                }
            }

            manager.stop().await.unwrap();
            println!("Shutdown complete");
        }
        _ => {
            println!("Usage: {} [start|stop|launch|attach <vm_id>]", args[0]);
            std::process::exit(1);
        }
    }
}
