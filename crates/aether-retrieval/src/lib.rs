#![forbid(unsafe_code)]
#[cfg(feature = "semantic-search")]
mod adapter;
pub mod context;
mod embedding;
pub mod memory;
mod search;
mod storage;
pub use embedding::*;
pub use search::*;
use sha2::{Digest, Sha256};
pub use storage::*;
pub fn hash(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
#[cfg(test)]
mod tests;

pub mod policy;
