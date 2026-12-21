//! Askzip: an archive that is smaller than a zip and answers questions without being unpacked.
#![forbid(unsafe_code)]

pub mod archive;
mod bert;
pub mod embed;
pub mod files;
pub mod search;
pub mod text;
pub mod vectors;
pub mod words;
