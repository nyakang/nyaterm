use crate::{SshMultiplexHandle, et::EtSessionConfig};
use rand::distr::{Alphanumeric, SampleString as _};
use russh::ChannelMsg;
use std::time::Duration;
use zeroize::Zeroizing;

pub(super) struct Credentials {
    pub id: String,
    pub key: Zeroizing<[u8; 32]>,
}
fn parse(output: &[u8]) -> Result<Option<Credentials>, String> {
    for line in output.split(|b| *b == b'\n') {
        let Ok(line) = std::str::from_utf8(line) else {
            continue;
        };
        let Some(value) = line.trim().strip_prefix("IDPASSKEY:") else {
            continue;
        };
        let Some((id, key)) = value.split_once('/') else {
            return Err("Invalid ET bootstrap credentials".into());
        };
        if id.len() != 16
            || key.len() != 32
            || !id
                .bytes()
                .chain(key.bytes())
                .all(|b| b.is_ascii_alphanumeric())
        {
            return Err("Invalid ET bootstrap credentials".into());
        }
        let mut secret = Zeroizing::new([0; 32]);
        secret.copy_from_slice(key.as_bytes());
        return Ok(Some(Credentials {
            id: id.into(),
            key: secret,
        }));
    }
    Ok(None)
}
pub(super) fn start(
    config: &EtSessionConfig,
    connection: &SshMultiplexHandle,
) -> Result<Credentials, String> {
    let config = config.clone();
    let connection = connection.clone();
    let runtime = connection.clone();
    runtime.block_on(async move {
        config.ssh.attempt.until_cancelled(async {
            tokio::time::timeout(Duration::from_secs(30), async {
                let claim = connection.claim_primary_session();
                let target = connection.target_handle();
                let mut channel = target.lock().await.channel_open_session().await.map_err(|_| "Unable to open ET bootstrap channel")?;
                let path = config.settings.server_path.replace('\'', "'\\''");
                channel.exec(true, format!("PATH=\"$PATH:/usr/local/bin:/opt/homebrew/bin:/usr/local/sbin\"; export PATH; exec '{path}'")).await.map_err(|_| "ET bootstrap command was rejected")?;
                drop(claim);
                let id = Alphanumeric.sample_string(&mut rand::rng(), 13);
                let key = Zeroizing::new(Alphanumeric.sample_string(&mut rand::rng(), 32));
                let input = Zeroizing::new(format!("XXX{id}/{}_xterm-256color\n", key.as_str()));
                channel.data(input.as_bytes()).await.map_err(|_| "Unable to send ET bootstrap input")?;
                channel.eof().await.map_err(|_| "Unable to finish ET bootstrap input")?;
                let mut output = Zeroizing::new(Vec::new()); let mut status = None;
                while let Some(message) = channel.wait().await {
                    match message {
                        ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. } => {
                            if output.len() + data.len() > 64 * 1024 { let _ = channel.close().await; return Err("ET bootstrap response exceeded its limit".to_string()); }
                            output.extend_from_slice(&data);
                            if let Some(end) = output.iter().rposition(|b| *b == b'\n') && let Some(result) = parse(&output[..=end])? { let _ = channel.close().await; return Ok(result); }
                        }
                        ChannelMsg::ExitStatus { exit_status } => status = Some(exit_status),
                        _ => {},
                    }
                }
                if let Some(result) = parse(&output)? { return Ok(result); }
                Err(if status == Some(127) { "etterminal was not found on the remote host" } else { "etterminal did not return session credentials" }.into())
            }).await.map_err(|_| "ET bootstrap timed out".to_string())?
        }).await.map_err(anyhow::Error::msg)?.map_err(anyhow::Error::msg)
    }).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::parse;
    #[test]
    fn parses_banners_without_echoing_invalid_credentials() {
        let data = b"banner\r\nIDPASSKEY:abcdefghijklmnop/0123456789abcdefghijklmnopqrstuv\r\n";
        assert!(parse(data).unwrap().is_some());
        let error = parse(b"IDPASSKEY:private/secret\n").err().unwrap();
        assert!(!error.contains("secret"));
        assert!(!error.contains("private"));
    }
}
