#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    if let Err(err) = ragite_chunking::check_docling(&text) {
        panic!("{err}");
    }
});
