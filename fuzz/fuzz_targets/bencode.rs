#![no_main]

#[allow(dead_code)]
#[path = "../../src/bencode.rs"]
mod bencode;

libfuzzer_sys::fuzz_target!(|input: &[u8]| {
    let mut input = input;
    let _ = bencode::parse(&mut input, 0, &mut 1_000_000usize);
});
