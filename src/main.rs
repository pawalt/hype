use std::{net::Ipv4Addr, path::PathBuf};

use anyhow::Result;
use tokio::{
    io::AsyncWriteExt,
    net::UnixStream,
};

use crate::{
    constants::{BRIDGE_IP, BRIDGE_NAME, CONTROL_SOCKET, INITRD_PATH, KERNEL_PATH, ROOT_DIR, TAP_IP, TAP_NAME},
    vm::VMConfig,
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

            let config = VMConfig {
                vm_id: 0,
                rootfs_path: ROOT_DIR.to_string(),
                ip: TAP_IP.parse::<Ipv4Addr>().unwrap(),
                gateway: BRIDGE_IP.split('/').next().unwrap().parse::<Ipv4Addr>().unwrap(),
                kernel_path: KERNEL_PATH.to_string(),
                initrd_path: INITRD_PATH.to_string(),
                bridge_name: BRIDGE_NAME.to_string(),
                tap_name: TAP_NAME.to_string(),
                mac_address: "52:54:00:12:34:56".to_string(),
                tmp_dir: PathBuf::new(),
            };

            vm::launch_vm(config).await.unwrap();
        }
        _ => {
            println!("Usage: {} [stop|launch]", cmd);
            std::process::exit(1);
        }
    }
}
