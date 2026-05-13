//! C906 (XuanTie) L1 dcache maintenance operations for SG2002.
//!
//! On the C906, ion DMA buffers are accessed via two different virtual
//! addresses (user-space mmap and kernel phys_to_virt). Per-VA cache
//! ops (`dcache.cva`/`dcache.iva`) cannot reliably flush dirty lines
//! written through the other VA. Use `dcache.call`/`dcache.ciall`/
//! `dcache.iall` (full-dcache ops) instead.

/// Clean ALL dirty L1 dcache lines to next-level memory (dcache.call).
///
/// # Safety
/// Must run in M-mode or S-mode with `mxstatus.theadisaee=1`.
#[cfg(target_arch = "riscv64")]
#[inline(always)]
pub unsafe fn dcache_call() {
    core::arch::asm!(".insn r 0x0b, 0, 0, x0, x0, x1");
}

/// Invalidate ALL L1 dcache lines (dcache.iall).
#[cfg(target_arch = "riscv64")]
#[inline(always)]
pub unsafe fn dcache_iall() {
    core::arch::asm!(".insn r 0x0b, 0, 0, x0, x0, x2");
}

/// Clean + invalidate ALL L1 dcache lines (dcache.ciall).
#[cfg(target_arch = "riscv64")]
#[inline(always)]
pub unsafe fn dcache_ciall() {
    core::arch::asm!(".insn r 0x0b, 0, 0, x0, x0, x3");
}

/// Clean ALL dirty L1 dcache lines, then issue a memory fence.
#[cfg(target_arch = "riscv64")]
pub fn flush_all() {
    unsafe {
        dcache_call();
        core::arch::asm!("fence iorw, iorw");
    }
}

/// Clean + invalidate ALL L1 dcache lines, then issue a memory fence.
#[cfg(target_arch = "riscv64")]
pub fn flush_inv_all() {
    unsafe {
        dcache_ciall();
        core::arch::asm!("fence iorw, iorw");
    }
}

/// Invalidate ALL L1 dcache lines, then issue a memory fence.
#[cfg(target_arch = "riscv64")]
pub fn inv_all() {
    unsafe {
        dcache_iall();
        core::arch::asm!("fence iorw, iorw");
    }
}

#[cfg(not(target_arch = "riscv64"))]
pub fn flush_all() {}
#[cfg(not(target_arch = "riscv64"))]
pub fn flush_inv_all() {}
#[cfg(not(target_arch = "riscv64"))]
pub fn inv_all() {}
