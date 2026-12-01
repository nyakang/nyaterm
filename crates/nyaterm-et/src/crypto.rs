use blake2::{
    Blake2bMac,
    digest::{KeyInit as _, Mac as _, consts::U32},
};
use crypto_secretbox::{XSalsa20Poly1305, aead::Aead as _};
use subtle::ConstantTimeEq as _;
use zeroize::Zeroizing;

use crate::client::Error;

pub(crate) struct Cipher {
    base: Zeroizing<[u8; 32]>,
    key: Zeroizing<[u8; 32]>,
    nonce: [u8; 24],
    direction: u8,
}
impl Cipher {
    pub fn new(key: &[u8; 32], direction: u8) -> Self {
        let mut nonce = [0; 24];
        nonce[23] = direction;
        Self {
            base: Zeroizing::new(*key),
            key: Zeroizing::new(*key),
            nonce,
            direction,
        }
    }
    fn next(&self) -> Result<[u8; 24], Error> {
        let mut nonce = self.nonce;
        for byte in &mut nonce[..23] {
            *byte = byte.wrapping_add(1);
            if *byte != 0 {
                return Ok(nonce);
            }
        }
        Err(Error::History)
    }
    pub fn seal(&mut self, plain: &[u8]) -> Result<Vec<u8>, Error> {
        let next = self.next()?;
        let cipher = XSalsa20Poly1305::new((&*self.key).into());
        let result = cipher
            .encrypt((&next).into(), plain)
            .map_err(|_| Error::Authentication)?;
        self.nonce = next;
        Ok(result)
    }
    pub fn open(&mut self, sealed: &[u8]) -> Result<Vec<u8>, Error> {
        let next = self.next()?;
        let cipher = XSalsa20Poly1305::new((&*self.key).into());
        let result = cipher
            .decrypt((&next).into(), sealed)
            .map_err(|_| Error::Authentication)?;
        self.nonce = next;
        Ok(result)
    }
    pub fn rekey(&mut self, salt: &[u8]) -> Result<(), Error> {
        if salt.len() != 32 {
            return Err(Error::Authentication);
        }
        self.key.copy_from_slice(&hash(&self.base, salt));
        self.nonce = [0; 24];
        self.nonce[23] = self.direction;
        Ok(())
    }
}
fn hash(key: &[u8; 32], message: &[u8]) -> Vec<u8> {
    let mut mac =
        <Blake2bMac<U32> as blake2::digest::KeyInit>::new_from_slice(key).expect("32-byte key");
    mac.update(message);
    mac.finalize().into_bytes().to_vec()
}
pub(crate) fn connection_proof(key: &[u8; 32], id: &str, challenge: &[u8]) -> Vec<u8> {
    let mut message = format!(
        "EternalTerminal connect auth v2\0{}\0{}\0{}\0{}\0",
        6,
        id.len(),
        id,
        challenge.len()
    )
    .into_bytes();
    message.extend_from_slice(challenge);
    message.extend_from_slice(b"\x000");
    hash(key, &message)
}
pub(crate) fn reset_proof(
    key: &[u8; 32],
    id: &str,
    challenge: &[u8],
    status: i32,
    reset: bool,
    salt: &[u8],
) -> Vec<u8> {
    let mut message = format!(
        "EternalTerminal reset decision v3\0{}\0{}\0{}\0",
        6,
        id,
        challenge.len()
    )
    .into_bytes();
    message.extend_from_slice(challenge);
    message.extend_from_slice(
        format!("\0{}\0{}\0{}\0", status, u8::from(reset), salt.len()).as_bytes(),
    );
    message.extend_from_slice(salt);
    hash(key, &message)
}
pub(crate) fn verify(proof: &[u8], expected: &[u8]) -> Result<(), Error> {
    if bool::from(proof.ct_eq(expected)) {
        Ok(())
    } else {
        Err(Error::Authentication)
    }
}
