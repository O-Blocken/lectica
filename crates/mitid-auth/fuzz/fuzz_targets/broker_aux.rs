#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    mitid_auth::fuzzing::fuzz_broker_aux(data);
});
