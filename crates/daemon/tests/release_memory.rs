//! #82: after a stop, freed heap memory goes back to the OS (glibc keeps it
//! otherwise). Its own test binary, so no other test allocates meanwhile.

use furikaerukoto_daemon::trim::release_free_memory;

/// Anonymous resident memory of this process in MB.
fn anon_mb() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let kb: u64 = status
        .lines()
        .find_map(|l| l.strip_prefix("RssAnon:"))
        .and_then(|v| v.split_whitespace().next())
        .and_then(|v| v.parse().ok())
        .unwrap();
    kb / 1024
}

#[test]
#[cfg(target_env = "gnu")]
fn freed_packets_are_returned_to_the_system() {
    // Like a ring buffer: packet-sized blocks with small long-lived
    // allocations (pipeline state, strings) between them. Once the packets
    // are freed, the heap is full of holes that free() never returns.
    let mut packets = Vec::new();
    let mut survivors = Vec::new();
    for i in 0..3000u32 {
        packets.push(vec![(i % 251) as u8; 60_000]);
        survivors.push(vec![1u8; 64]);
    }
    let full = anon_mb();
    assert!(full > 150, "the test did not allocate: {full} MB");
    drop(packets);
    release_free_memory();
    let after = anon_mb();
    assert!(
        after < full / 4,
        "{after} MB still resident after freeing {full} MB"
    );
    drop(survivors);
}
