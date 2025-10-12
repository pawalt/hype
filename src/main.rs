use std::process::{Output, Stdio};

use anyhow::{bail, Result};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream},
    process::{Child, Command},
};
use tokio_util::sync::CancellationToken;

const ROOT_DIR: &str = "/srv/ch-rootfs";
const SOCKET_PATH: &str = "/tmp/vu-virtiofs-rootfs.sock";
const API_SOCKET_PATH: &str = "/tmp/cloud-hypervisor.sock";
const CONTROL_SOCKET: &str = "/tmp/hype-control.sock";
const KERNEL_PATH: &str = "./vmlinux-x86_64";
const INITRD_PATH: &str = "/tmp/initramfs-virtiofs.cpio.gz";
const BRIDGE_NAME: &str = "vmbr0";
const BRIDGE_NETWORK: &str = "10.30.0.0/24";
const BRIDGE_IP: &str = "10.30.0.1/24";
const TAP_NAME: &str = "tap0";
const TAP_IP: &str = "10.30.0.2";

async fn run_privileged_command(args: &[String]) -> Result<Output> {
    let mut command = Command::new("sudo");
    command.args(args);
    let output = command.output().await?;
    Ok(output)
}

async fn setup_bridge_and_nat() -> Result<()> {
    // idempotently create the bridge
    let output = run_privileged_command(&[
        "ip".to_string(),
        "link".to_string(),
        "show".to_string(),
        BRIDGE_NAME.to_string(),
    ])
    .await?;
    if !output.status.success() {
        let output = run_privileged_command(&[
            "ip".to_string(),
            "link".to_string(),
            "add".to_string(),
            BRIDGE_NAME.to_string(),
            "type".to_string(),
            "bridge".to_string(),
        ])
        .await?;
        if !output.status.success() {
            bail!("failed to create bridge");
        }
    }

    // add the IP address to the bridge
    let output = run_privileged_command(&[
        "ip".to_string(),
        "addr".to_string(),
        "show".to_string(),
        BRIDGE_NAME.to_string(),
    ])
    .await?;
    if !output.status.success() {
        bail!("failed to add IP address to bridge");
    }
    let string_output = String::from_utf8(output.stdout)?;
    if !string_output.contains(BRIDGE_IP) {
        let output = run_privileged_command(&[
            "ip".to_string(),
            "addr".to_string(),
            "add".to_string(),
            BRIDGE_IP.to_string(),
            "dev".to_string(),
            BRIDGE_NAME.to_string(),
        ])
        .await?;
        if !output.status.success() {
            bail!("failed to add IP address to bridge");
        }
    }

    // ensure the bridge is up
    let output = run_privileged_command(&[
        "ip".to_string(),
        "link".to_string(),
        "set".to_string(),
        BRIDGE_NAME.to_string(),
        "up".to_string(),
    ])
    .await?;
    if !output.status.success() {
        bail!("failed to bring bridge up");
    }

    // get the default network interface for NAT
    let output = run_privileged_command(&[
        "ip".to_string(),
        "route".to_string(),
        "show".to_string(),
        "default".to_string(),
    ])
    .await?;
    if !output.status.success() {
        bail!("failed to get default network interface for NAT");
    }
    let string_output = String::from_utf8(output.stdout)?;
    let default_iface = string_output
        .lines()
        .find(|line| line.contains("dev"))
        .unwrap();
    let default_iface = default_iface.split_whitespace().nth(1).unwrap();
    if default_iface == BRIDGE_NAME {
        bail!("default network interface is the bridge");
    }

    // setup iptables NAT rules idempotently
    let output = run_privileged_command(&[
        "iptables".to_string(),
        "-t".to_string(),
        "nat".to_string(),
        "-C".to_string(),
        "POSTROUTING".to_string(),
        "-s".to_string(),
        BRIDGE_NETWORK.to_string(),
        "-o".to_string(),
        default_iface.to_string(),
        "-j".to_string(),
        "MASQUERADE".to_string(),
    ])
    .await?;
    if !output.status.success() {
        // rule doesn't exist, add it
        let output = run_privileged_command(&[
            "iptables".to_string(),
            "-t".to_string(),
            "nat".to_string(),
            "-A".to_string(),
            "POSTROUTING".to_string(),
            "-s".to_string(),
            BRIDGE_NETWORK.to_string(),
            "-o".to_string(),
            default_iface.to_string(),
            "-j".to_string(),
            "MASQUERADE".to_string(),
        ])
        .await?;
        if !output.status.success() {
            bail!("failed to add NAT rule");
        }
    }

    // setup iptables FORWARD rules idempotently
    let output = run_privileged_command(&[
        "iptables".to_string(),
        "-C".to_string(),
        "FORWARD".to_string(),
        "-i".to_string(),
        BRIDGE_NAME.to_string(),
        "-o".to_string(),
        default_iface.to_string(),
        "-j".to_string(),
        "ACCEPT".to_string(),
    ])
    .await?;
    if !output.status.success() {
        // rule doesn't exist, add it
        let output = run_privileged_command(&[
            "iptables".to_string(),
            "-A".to_string(),
            "FORWARD".to_string(),
            "-i".to_string(),
            BRIDGE_NAME.to_string(),
            "-o".to_string(),
            default_iface.to_string(),
            "-j".to_string(),
            "ACCEPT".to_string(),
        ])
        .await?;
        if !output.status.success() {
            bail!("failed to add FORWARD rule");
        }
    }

    // setup iptables FORWARD rules idempotently
    let output = run_privileged_command(&[
        "iptables".to_string(),
        "-C".to_string(),
        "FORWARD".to_string(),
        "-i".to_string(),
        default_iface.to_string(),
        "-o".to_string(),
        BRIDGE_NAME.to_string(),
        "-m".to_string(),
        "state".to_string(),
        "--state".to_string(),
        "RELATED,ESTABLISHED".to_string(),
        "-j".to_string(),
        "ACCEPT".to_string(),
    ])
    .await?;
    if !output.status.success() {
        // rule doesn't exist, add it
        let output = run_privileged_command(&[
            "iptables".to_string(),
            "-A".to_string(),
            "FORWARD".to_string(),
            "-i".to_string(),
            default_iface.to_string(),
            "-o".to_string(),
            BRIDGE_NAME.to_string(),
            "-m".to_string(),
            "state".to_string(),
            "--state".to_string(),
            "RELATED,ESTABLISHED".to_string(),
            "-j".to_string(),
            "ACCEPT".to_string(),
        ])
        .await?;
        if !output.status.success() {
            bail!("failed to add FORWARD rule");
        }
    }

    Ok(())
}

async fn setup_tap() -> Result<()> {
    // idempotently delete the tap interface
    let output = run_privileged_command(&[
        "ip".to_string(),
        "link".to_string(),
        "show".to_string(),
        TAP_NAME.to_string(),
    ])
    .await?;
    if output.status.success() {
        // tap interface exists, delete it
        let output = run_privileged_command(&[
            "ip".to_string(),
            "link".to_string(),
            "delete".to_string(),
            TAP_NAME.to_string(),
        ])
        .await?;
        if !output.status.success() {
            bail!("failed to delete tap interface");
        }
    }

    // create the tap interface
    let output = run_privileged_command(&[
        "ip".to_string(),
        "tuntap".to_string(),
        "add".to_string(),
        TAP_NAME.to_string(),
        "mode".to_string(),
        "tap".to_string(),
    ])
    .await?;
    if !output.status.success() {
        bail!("failed to create tap interface");
    }

    // attach the tap interface to the bridge
    let output = run_privileged_command(&[
        "ip".to_string(),
        "link".to_string(),
        "set".to_string(),
        TAP_NAME.to_string(),
        "master".to_string(),
        BRIDGE_NAME.to_string(),
    ])
    .await?;
    if !output.status.success() {
        bail!("failed to attach tap interface to bridge");
    }

    // bring the tap interface up
    let output = run_privileged_command(&[
        "ip".to_string(),
        "link".to_string(),
        "set".to_string(),
        TAP_NAME.to_string(),
        "up".to_string(),
    ])
    .await?;
    if !output.status.success() {
        bail!("failed to bring tap interface up");
    }

    Ok(())
}

async fn stop_vm() -> Result<()> {
    let mut stream = UnixStream::connect(CONTROL_SOCKET).await?;

    stream.write_all(b"stop").await?;

    Ok(())
}

async fn start_virtiofsd() -> Result<Child> {
    let mut command = Command::new("sudo");
    command.stdout(Stdio::inherit());
    command.stderr(Stdio::inherit());
    command.args(&[
        "virtiofsd".to_string(),
        "--socket-path".to_string(),
        SOCKET_PATH.to_string(),
        "--shared-dir".to_string(),
        ROOT_DIR.to_string(),
        "--cache".to_string(),
        "auto".to_string(),
        "--sandbox".to_string(),
        "none".to_string(),
        "--announce-submounts".to_string(),
    ]);

    let child = command.spawn()?;
    Ok(child)
}
async fn start_cloud_hypervisor() -> Result<Child> {
    let mut command = Command::new("sudo");
    command.stdout(Stdio::inherit());
    command.stderr(Stdio::inherit());
    command.stdin(Stdio::inherit());
    command.args(&[
        "cloud-hypervisor".to_string(),
        "--api-socket".to_string(),
        API_SOCKET_PATH.to_string(),
        "--kernel".to_string(),
        KERNEL_PATH.to_string(),
        "--initramfs".to_string(),
        INITRD_PATH.to_string(),
        "--cmdline".to_string(),
        format!(
            "console=ttyS0 rw rootfstype=virtiofs ip={}::{}:255.255.255.0::eth0:off",
            TAP_IP, BRIDGE_IP
        )
        .to_string(),
        "--fs".to_string(),
        format!(
            "tag=rootfs,socket={},num_queues=1,queue_size=1024",
            SOCKET_PATH
        ),
        "--net".to_string(),
        format!("tap={},mac=52:54:00:12:34:56", TAP_NAME),
        "--serial".to_string(),
        "tty".to_string(),
        "--console".to_string(),
        "off".to_string(),
        "--memory".to_string(),
        "size=2048M,shared=on".to_string(),
        "--cpus".to_string(),
        "boot=4".to_string(),
    ]);
    let child = command.spawn()?;
    Ok(child)
}

async fn cleanup_old_sockets() -> Result<()> {
    run_privileged_command(&["rm".to_string(), "-f".to_string(), SOCKET_PATH.to_string()]).await?;
    run_privileged_command(&[
        "rm".to_string(),
        "-f".to_string(),
        CONTROL_SOCKET.to_string(),
    ])
    .await?;
    let output = run_privileged_command(&[
        "rm".to_string(),
        "-f".to_string(),
        API_SOCKET_PATH.to_string(),
    ])
    .await?;
    if !output.status.success() {
        bail!("failed to remove API socket");
    }

    Ok(())
}

async fn launch_vm() -> Result<()> {
    setup_bridge_and_nat().await?;
    setup_tap().await?;

    // remove existing sockets
    cleanup_old_sockets().await?;

    // create the control socket
    let listener = UnixListener::bind(CONTROL_SOCKET)?;
    let token = CancellationToken::new();

    let tok = token.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let token = tok.clone();
            let mut buf = [0; 256];
            let n = stream.read(&mut buf).await.unwrap();
            let buf_str = String::from_utf8_lossy(&buf[..n]);
            println!("Received control signal: {}, {}", buf_str, buf_str.len());
            if buf_str.trim() == "stop" {
                println!("Received stop signal");
                token.cancel();
            }
        }
    });

    // start virtiofsd
    let mut virtiofsd = start_virtiofsd().await?;
    println!("Started virtiofsd (PID: {})", virtiofsd.id().unwrap());

    // wait for virtiofsd to start
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;

    // start cloud-hypervisor
    let mut cloud_hypervisor = start_cloud_hypervisor().await?;
    println!(
        "Started cloud-hypervisor (PID: {})",
        cloud_hypervisor.id().unwrap()
    );

    tokio::select! {
        _ = token.cancelled() => {
            println!("Received shutdown signal");
            run_privileged_command(&[
                "ch-remote".to_string(),
                "--api-socket".to_string(),
                API_SOCKET_PATH.to_string(),
                "shutdown".to_string(),
            ]).await?;
            run_privileged_command(&[
                "ch-remote".to_string(),
                "--api-socket".to_string(),
                API_SOCKET_PATH.to_string(),
                "shutdown-vmm".to_string(),
            ]).await?;
            cloud_hypervisor.wait().await?;
            virtiofsd.wait().await?;
            println!("VM shutdown complete");
        }
    }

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
            launch_vm().await.unwrap();
        }
        _ => {
            println!("Usage: {} [stop|launch]", cmd);
            std::process::exit(1);
        }
    }
}
