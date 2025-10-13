use anyhow::{bail, Result};

use crate::{
    constants::{BRIDGE_IP, BRIDGE_NAME, BRIDGE_NETWORK},
    util::run_command,
};

pub async fn setup_bridge_and_nat() -> Result<()> {
    // idempotently create the bridge
    let output = run_command(&[
        "ip".to_string(),
        "link".to_string(),
        "show".to_string(),
        BRIDGE_NAME.to_string(),
    ])
    .await?;
    if !output.status.success() {
        let output = run_command(&[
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
    let output = run_command(&[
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
        let output = run_command(&[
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
    let output = run_command(&[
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
    let output = run_command(&[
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
    let output = run_command(&[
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
        let output = run_command(&[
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
    let output = run_command(&[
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
        let output = run_command(&[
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
    let output = run_command(&[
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
        let output = run_command(&[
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
