use std::{net::Ipv4Addr, path::PathBuf, process::Stdio, sync::Arc};

use anyhow::{bail, Result};
use tempdir::TempDir;
use tokio::{
    process::{Child, Command},
    sync::Mutex,
    task::JoinHandle,
};
use tokio_util::sync::CancellationToken;

use crate::util::run_command;

const VIRTIOFS_SOCKET: &str = "virtiofs.sock";
const API_SOCKET: &str = "cloud-hypervisor.sock";
const SERIAL_SOCKET: &str = "serial.sock";

struct VMInner {
    virtiofsd: Mutex<Child>,
    cloud_hypervisor: Mutex<Child>,
}

pub struct VM {
    inner: Arc<VMInner>,
    pub config: VMConfig,
    pub token: CancellationToken,
    _tmp_guard: TempDir,
    pub join_handle: JoinHandle<()>,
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

    pub fn serial_socket_path(&self) -> PathBuf {
        self.tmp_dir.join(SERIAL_SOCKET)
    }
}

pub async fn launch_vm(mut config: VMConfig, token: CancellationToken) -> Result<VM> {
    setup_tap(&config).await?;

    // create the bundle path root
    let tmp_guard = TempDir::new(format!("vm_bundle_{}", config.vm_id).as_ref())?;
    config.tmp_dir = tmp_guard.path().to_path_buf();

    // start virtiofsd
    let virtiofsd = start_virtiofsd(&config).await?;
    println!("Started virtiofsd (PID: {})", virtiofsd.id().unwrap());

    // wait for virtiofsd to start
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;

    // start cloud-hypervisor
    let cloud_hypervisor = start_cloud_hypervisor(&config).await?;
    println!(
        "Started cloud-hypervisor (PID: {})",
        cloud_hypervisor.id().unwrap()
    );
    println!(
        "Serial console available at: {}",
        config.serial_socket_path().display()
    );
    println!(
        "Attach with: sudo sh -c '( stty raw -echo -isig; trap \"stty sane\" EXIT; socat - \"UNIX-CONNECT:{}\" )'",
        config.serial_socket_path().display()
    );
    println!("Or use PTY bridge: sudo socat pty,link=/tmp/ttyCH,raw,echo=0,wait-slave UNIX-CONNECT:{} & screen /tmp/ttyCH",
        config.serial_socket_path().display()
    );
    println!("Note: Ctrl+C will work in the guest. To exit: Ctrl+C then type 'exit' or close terminal");

    let select_token = token.clone();
    let api_socket = config.api_socket_path().to_string_lossy().to_string();

    let inner = Arc::new(VMInner {
        virtiofsd: Mutex::new(virtiofsd),
        cloud_hypervisor: Mutex::new(cloud_hypervisor),
    });

    let inner_clone = inner.clone();
    let join_handle = tokio::spawn(async move {
        tokio::select! {
            _ = select_token.cancelled() => {
                println!("Received shutdown signal");
                println!("Sending shutdown signal to cloud-hypervisor at {}", api_socket);
                run_command(&[
                    "ch-remote".to_string(),
                    "--api-socket".to_string(),
                    api_socket.clone(),
                    "shutdown".to_string(),
                ]).await.unwrap();
                println!("Sent shutdown signal to cloud-hypervisor");
                run_command(&[
                    "ch-remote".to_string(),
                    "--api-socket".to_string(),
                    api_socket,
                    "shutdown-vmm".to_string(),
                ]).await.unwrap();
                println!("Sent shutdown signal to cloud-hypervisor-vmm");
                inner_clone.cloud_hypervisor.lock().await.wait().await.unwrap();
                println!("Waited for cloud-hypervisor to shutdown");
                inner_clone.virtiofsd.lock().await.wait().await.unwrap();
                println!("VM shutdown complete");
            }
        }
    });

    let vm = VM {
        inner,
        config,
        token,
        _tmp_guard: tmp_guard,
        join_handle,
    };

    Ok(vm)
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
            "console=ttyS0,115200 rw rootfstype=virtiofs ip={}::{}:255.255.255.0::eth0:off",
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
        format!("socket={}", config.serial_socket_path().display()),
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
