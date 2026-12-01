use crate::client::Error;
use prost::Message;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};

pub(crate) const HANDSHAKE_LIMIT: usize = 4096;
pub(crate) const FRAME_LIMIT: usize = 4 * 1024 * 1024;
pub(crate) const CATCHUP_LIMIT: usize = 40 * 1024 * 1024;
pub(crate) const IDLE: Duration = Duration::from_secs(30);

// Grow with received bytes rather than allocating an unauthenticated advertised length.
async fn read_bytes<R: AsyncRead + Unpin>(reader: &mut R, length: usize) -> Result<Vec<u8>, Error> {
    let mut result = Vec::new();
    let mut chunk = [0; 16384];
    while result.len() < length {
        let n = (length - result.len()).min(chunk.len());
        tokio::time::timeout(IDLE, reader.read_exact(&mut chunk[..n]))
            .await
            .map_err(|_| Error::Timeout)??;
        result.extend_from_slice(&chunk[..n]);
    }
    Ok(result)
}
pub(crate) async fn read_proto<M: Message + Default, R: AsyncRead + Unpin>(
    reader: &mut R,
    limit: usize,
) -> Result<M, Error> {
    M::decode(read_proto_bytes(reader, limit).await?.as_slice()).map_err(|_| Error::Malformed)
}
pub(crate) async fn read_proto_bytes<R: AsyncRead + Unpin>(
    reader: &mut R,
    limit: usize,
) -> Result<Vec<u8>, Error> {
    let length = tokio::time::timeout(IDLE, reader.read_u64_le())
        .await
        .map_err(|_| Error::Timeout)??;
    if length > limit as u64 {
        return Err(Error::Malformed);
    }
    read_bytes(reader, length as usize).await
}

// Borrow each packet from the bounded wire buffer. Decoding repeated bytes into
// Vec<Vec<u8>> would let tiny entries amplify an unauthenticated recovery message.
pub(crate) fn next_catchup_packet<'a>(data: &mut &'a [u8]) -> Result<Option<&'a [u8]>, Error> {
    use prost::encoding::{DecodeContext, WireType, decode_key, skip_field};
    while !data.is_empty() {
        let (tag, wire_type) = decode_key(data).map_err(|_| Error::Malformed)?;
        if tag != 1 {
            skip_field(wire_type, tag, data, DecodeContext::default())
                .map_err(|_| Error::Malformed)?;
            continue;
        }
        if wire_type != WireType::LengthDelimited {
            return Err(Error::Malformed);
        }
        let length = prost::decode_length_delimiter(&mut *data).map_err(|_| Error::Malformed)?;
        if !(18..=FRAME_LIMIT).contains(&length) || length > data.len() {
            return Err(Error::Malformed);
        }
        let (packet, remaining) = data.split_at(length);
        *data = remaining;
        return Ok(Some(packet));
    }
    Ok(None)
}
pub(crate) async fn write_proto<M: Message, W: AsyncWrite + Unpin>(
    writer: &mut W,
    message: &M,
) -> Result<(), Error> {
    let data = message.encode_to_vec();
    write_bytes(writer, &(data.len() as u64).to_le_bytes()).await?;
    write_bytes(writer, &data).await
}
pub(crate) async fn write_bytes<W: AsyncWrite + Unpin>(
    writer: &mut W,
    mut data: &[u8],
) -> Result<(), Error> {
    while !data.is_empty() {
        let n = tokio::time::timeout(IDLE, writer.write(data))
            .await
            .map_err(|_| Error::Timeout)??;
        if n == 0 {
            return Err(std::io::Error::from(std::io::ErrorKind::WriteZero).into());
        }
        data = &data[n..];
    }
    Ok(())
}
pub(crate) async fn write_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    data: &[u8],
) -> Result<(), Error> {
    write_bytes(writer, &(data.len() as u32).to_be_bytes()).await?;
    write_bytes(writer, data).await
}
pub(crate) async fn read_frame<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Vec<u8>, Error> {
    // An idle terminal may be quiet indefinitely; heartbeat owns liveness.
    let length = reader.read_u32().await? as usize;
    if !(18..=FRAME_LIMIT).contains(&length) {
        return Err(Error::Malformed);
    }
    read_bytes(reader, length).await
}
