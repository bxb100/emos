//! A fast persistent file cache backed by `postcard` value encoding and LZ4 snapshots.

mod codec;
mod store;

pub use store::FileCache;
