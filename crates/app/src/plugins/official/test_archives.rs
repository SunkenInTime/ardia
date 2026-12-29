use std::io::Write;

use flate2::Compression;
use flate2::write::GzEncoder;
use sha2::{Digest, Sha256};

use super::archive::BLOCK;
use super::hex;

pub struct Entry<'a> {
    pub path: &'a str,
    pub body: &'a [u8],
    pub mode: u32,
    pub kind: u8,
}

pub fn file<'a>(path: &'a str, body: &'a [u8]) -> Entry<'a> {
    Entry {
        path,
        body,
        mode: 0o644,
        kind: b'0',
    }
}

fn octal_field(field: &mut [u8], value: u64) {
    let text = format!("{value:0width$o}", width = field.len() - 1);
    field[..text.len()].copy_from_slice(text.as_bytes());
}

pub fn tar(entries: &[Entry]) -> Vec<u8> {
    let mut out = Vec::new();
    for entry in entries {
        let mut raw = [0u8; BLOCK];
        raw[..entry.path.len()].copy_from_slice(entry.path.as_bytes());
        octal_field(&mut raw[100..108], u64::from(entry.mode));
        octal_field(&mut raw[108..116], 0);
        octal_field(&mut raw[116..124], 0);
        octal_field(&mut raw[124..136], entry.body.len() as u64);
        octal_field(&mut raw[136..148], 0);
        raw[156] = entry.kind;
        raw[257..263].copy_from_slice(b"ustar\0");
        raw[263..265].copy_from_slice(b"00");
        raw[148..156].copy_from_slice(b"        ");
        let sum: u64 = raw.iter().map(|b| u64::from(*b)).sum();
        let text = format!("{sum:06o}\0 ");
        raw[148..156].copy_from_slice(text.as_bytes());
        out.extend_from_slice(&raw);
        out.extend_from_slice(entry.body);
        out.resize(out.len().div_ceil(BLOCK) * BLOCK, 0);
    }
    out.extend_from_slice(&[0u8; BLOCK * 2]);
    out
}

pub fn gz(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

pub fn sha(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}
