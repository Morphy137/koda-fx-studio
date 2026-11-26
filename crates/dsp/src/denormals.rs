//! Per-thread denormal flushing for real-time threads (audio callbacks and their workers).
//!
//! Denormal floats are tens of times slower on x86 and appear in every decaying filter tail;
//! setting FTZ/DAZ once per thread removes them. This touches only the CPU's own control
//! register: no OS call and no I/O.

/// MXCSR bits: flush-to-zero (bit 15) and denormals-are-zero (bit 6).
#[cfg(target_arch = "x86_64")]
const MXCSR_FLUSH_DENORMALS: u32 = 0x8040;

/// Makes the current thread flush denormal numbers to zero (x86_64: sets FTZ and DAZ).
///
/// The setting is per thread and lasts until the thread ends. A no-op on other architectures.
#[cfg(target_arch = "x86_64")]
pub fn flush_denormals() {
    let mut control_register = 0u32;
    // SAFETY: STMXCSR stores the 32-bit MXCSR register into the pointed-to location, which is a
    // live local; the instruction touches no other memory and no stack.
    unsafe {
        std::arch::asm!(
            "stmxcsr [{address}]",
            address = in(reg) &mut control_register,
            options(nostack, preserves_flags)
        );
    }
    control_register |= MXCSR_FLUSH_DENORMALS;
    // SAFETY: LDMXCSR loads MXCSR from a live local holding the previous value with only the
    // documented FTZ and DAZ bits added, which is a valid register value.
    unsafe {
        std::arch::asm!(
            "ldmxcsr [{address}]",
            address = in(reg) &control_register,
            options(nostack, readonly, preserves_flags)
        );
    }
}

/// Makes the current thread flush denormal numbers to zero (no-op on this architecture).
#[cfg(not(target_arch = "x86_64"))]
pub fn flush_denormals() {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::hint::black_box;

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn flushing_turns_denormal_products_into_zero() {
        let handle = std::thread::spawn(|| {
            let denormal = black_box(f32::MIN_POSITIVE / 4.0);
            assert!(denormal > 0.0);
            let before = black_box(denormal * black_box(1.0));
            flush_denormals();
            let after = black_box(denormal * black_box(1.0));
            (before, after)
        });
        let (before, after) = handle.join().unwrap();
        assert!(before > 0.0, "denormals should survive before flushing");
        assert_eq!(after, 0.0);
    }
}
