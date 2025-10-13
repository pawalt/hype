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

#[tokio::main]
async fn main() {
    let args = std::env::args().collect::<Vec<String>>();

    if args.len() < 2 {
        println!("Usage: {} [stop|launch]", args[0]);
        std::process::exit(1);
    }

    let cmd = args[1].as_str();

    match cmd {
        "stop" => {
            println!("Stopping VM");
            stop_vm().await.unwrap();
        }
        "launch" => {
            println!("Launching VM");

            host::setup_bridge_and_nat().await.unwrap();

            // Create the control socket first
            let _ = tokio::fs::remove_file(CONTROL_SOCKET).await;
            let listener = UnixListener::bind(CONTROL_SOCKET).unwrap();
            let root_token = CancellationToken::new();

            let mut manager = VMManager::new(
                BRIDGE_IP.to_string(),
                BRIDGE_NAME.to_string(),
                root_token.clone()
            );

            let vm_id = manager.launch_vm().await.unwrap();
            println!("Launched VM with ID: {}", vm_id);

            // Wait for stop signal via socket
            loop {
                match listener.accept().await {
                    Ok((mut stream, _)) => {
                        let mut buf = [0; 256];
                        if let Ok(n) = stream.read(&mut buf).await {
                            let buf_str = String::from_utf8_lossy(&buf[..n]);
                            println!("Received control signal: {}, {}", buf_str, buf_str.len());
                            if buf_str.trim() == "stop" {
                                println!("Received stop signal");
                                break;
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
            println!("Usage: {} [stop|launch]", cmd);
            std::process::exit(1);
        }
    }
}
