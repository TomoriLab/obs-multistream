//! Synthetic values for local format and keychain tests. No account or environment is read.

use super::Secret;

fn sample_field(length: usize) -> String {
    // Keep the byte count exact so a test can cross one protocol limit at a time.
    let mut bytes = vec![0; length];
    getrandom::fill(&mut bytes).expect("test entropy");
    for byte in &mut bytes {
        *byte = match *byte & 15 {
            digit @ 0..=9 => b'0' + digit,
            digit => b'a' + (digit - 10),
        };
    }
    String::from_utf8(bytes).expect("hexadecimal fixture")
}

pub(super) fn credentials(key_bytes: usize, passphrase_bytes: usize) -> Secret {
    Secret {
        key: sample_field(key_bytes).into(),
        password: sample_field(passphrase_bytes).into(),
    }
}
