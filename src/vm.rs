use std::{net::Ipv4Addr, path::PathBuf, process::Stdio};

use anyhow::{bail, Result};
use tempdir::TempDir;
use tokio::{
    io::AsyncReadExt,
    net::UnixListener,
    process::{Child, Command},
};
use tokio_util::sync::CancellationToken;

use crate::{constants::CONTROL_SOCKET, util::run_command};

const VIRTIOFS_SOCKET: &str = "virtiofs.sock";
const API_SOCKET: &str = "cloud-hypervisor.sock";

struct VM {
    virtiofsd: Child,
    cloud_hypervisor: Child,
    config: VMConfig,
    _tmp_guard: TempDir,
}

pub struct VMConfig {
    pub vm_id: usize,
    pub rootfs_path: String,
    pub ip: Ipv4Addr,
    pub gateway: Ipv4Addr,
    pub kernel_path: String,
    pub initrd_path: String,
    pub bridge_name: String,
    pub tap_name: String,
    pub mac_address: String,
    pub tmp_dir: PathBuf,
}

impl VMConfig {
    fn socket_path(&self) -> PathBuf {
        self.tmp_dir.join(VIRTIOFS_SOCKET)
    }

    fn api_socket_path(&self) -> PathBuf {
        self.tmp_dir.join(API_SOCKET)
    }
}

pub async fn launch_vm(mut config: VMConfig) -> Result<()> {
    setup_tap(&config).await?;

    // create the bundle path root
    let tmp_guard = TempDir::new(format!("vm_bundle_{}", config.vm_id).as_ref())?;
    config.tmp_dir = tmp_guard.path().to_path_buf();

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
    let mut virtiofsd = start_virtiofsd(&config).await?;
    println!("Started virtiofsd (PID: {})", virtiofsd.id().unwrap());

    // wait for virtiofsd to start
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;

    // start cloud-hypervisor
    let mut cloud_hypervisor = start_cloud_hypervisor(&config).await?;
    println!(
        "Started cloud-hypervisor (PID: {})",
        cloud_hypervisor.id().unwrap()
    );

    let api_socket = config.api_socket_path().to_string_lossy().to_string();
    tokio::select! {
        _ = token.cancelled() => {
            println!("Received shutdown signal");
            run_command(&[
                "ch-remote".to_string(),
                "--api-socket".to_string(),
                api_socket.clone(),
                "shutdown".to_string(),
            ]).await?;
            run_command(&[
                "ch-remote".to_string(),
                "--api-socket".to_string(),
                api_socket,
                "shutdown-vmm".to_string(),
            ]).await?;
            cloud_hypervisor.wait().await?;
            virtiofsd.wait().await?;
            println!("VM shutdown complete");
        }
    }

    Ok(())
}

pub async fn setup_tap(config: &VMConfig) -> Result<()> {
    // idempotently delete the tap interface
    let output = run_command(&[
        "ip".to_string(),
        "link".to_string(),
        "show".to_string(),
        config.tap_name.clone(),
    ])
    .await?;
    if output.status.success() {
        // tap interface exists, delete it
        let output = run_command(&[
            "ip".to_string(),
            "link".to_string(),
            "delete".to_string(),
            config.tap_name.clone(),
        ])
        .await?;
        if !output.status.success() {
            bail!("failed to delete tap interface");
        }
    }

    // create the tap interface
    let output = run_command(&[
        "ip".to_string(),
        "tuntap".to_string(),
        "add".to_string(),
        config.tap_name.clone(),
        "mode".to_string(),
        "tap".to_string(),
    ])
    .await?;
    if !output.status.success() {
        bail!("failed to create tap interface");
    }

    // attach the tap interface to the bridge
    let output = run_command(&[
        "ip".to_string(),
        "link".to_string(),
        "set".to_string(),
        config.tap_name.clone(),
        "master".to_string(),
        config.bridge_name.clone(),
    ])
    .await?;
    if !output.status.success() {
        bail!("failed to attach tap interface to bridge");
    }

    // bring the tap interface up
    let output = run_command(&[
        "ip".to_string(),
        "link".to_string(),
        "set".to_string(),
        config.tap_name.clone(),
        "up".to_string(),
    ])
    .await?;
    if !output.status.success() {
        bail!("failed to bring tap interface up");
    }

    Ok(())
}

pub async fn start_virtiofsd(config: &VMConfig) -> Result<Child> {
    let mut command = Command::new("virtiofsd");
    command.stdout(Stdio::inherit());
    command.stderr(Stdio::inherit());
    command.args(&[
        "--socket-path".to_string(),
        config.socket_path().to_string_lossy().to_string(),
        "--shared-dir".to_string(),
        config.rootfs_path.clone(),
        "--cache".to_string(),
        "auto".to_string(),
        "--sandbox".to_string(),
        "none".to_string(),
        "--announce-submounts".to_string(),
    ]);

    let child = command.spawn()?;
    Ok(child)
}

pub async fn start_cloud_hypervisor(config: &VMConfig) -> Result<Child> {
    let mut command = Command::new("cloud-hypervisor");
    command.stdout(Stdio::inherit());
    command.stderr(Stdio::inherit());
    command.stdin(Stdio::inherit());
    command.args(&[
        "--api-socket".to_string(),
        config.api_socket_path().to_string_lossy().to_string(),
        "--kernel".to_string(),
        config.kernel_path.clone(),
        "--initramfs".to_string(),
        config.initrd_path.clone(),
        "--cmdline".to_string(),
        format!(
            "console=ttyS0 rw rootfstype=virtiofs ip={}::{}:255.255.255.0::eth0:off",
            config.ip, config.gateway
        )
        .to_string(),
        "--fs".to_string(),
        format!(
            "tag=rootfs,socket={},num_queues=1,queue_size=1024",
            config.socket_path().to_string_lossy()
        ),
        "--net".to_string(),
        format!("tap={},mac={}", config.tap_name, config.mac_address),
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
