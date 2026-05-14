//! XuanTie cache maintenance operations for SG2002.
//!
//! On the C906, ion DMA buffers are accessed via two different virtual
//! addresses (user-space mmap and kernel phys_to_virt). Per-VA cache
//! ops (`dcache.cva`/`dcache.iva`) cannot reliably flush dirty lines
//! written through the other VA. Use `dcache.call`/`dcache.ciall`/
//! `dcache.iall` (full-dcache ops) instead.
//!
//! Additional DMA range ops below (`dcache.cpa`/`dcache.cipa` + `sync.is`)
//! are aligned with vendor Linux `arch/riscv/mm/cacheflush.c`.

// L1 缓存行大小为 64B
pub const L1_CACHE_BYTES: u64 = 64;

/// Clean ALL dirty L1 dcache lines to next-level memory (dcache.call).
#[inline(always)]
fn dcache_clean_all_instr() {
    unsafe { core::arch::asm!(".long 0x0010000b") };
}

/// Invalidate ALL L1 dcache lines (dcache.iall).
#[inline(always)]
fn dcache_invalidate_all_instr() {
    unsafe { core::arch::asm!(".long 0x0020000b") };
}

/// Clean + invalidate ALL L1 dcache lines (dcache.ciall).
#[inline(always)]
fn dcache_clean_invalidate_all_instr() {
    unsafe { core::arch::asm!(".long 0x0030000b") };
}

/// Clean L2 dcache line by physical address (dcache.cpa a0).
///
/// Encoding from vendor Linux: `.long 0x0295000b`.
#[inline(always)]
fn dcache_clean_line_by_pa_instr(paddr: u64) {
    unsafe {
        core::arch::asm!(
            ".long 0x0295000b",
            in("a0") paddr,
            options(nostack)
        );
    }
}

/// Clean+invalidate one cache line by physical address (dcache.cipa a0).
///
/// Encoding from vendor Linux: `.long 0x02b5000b`.
#[inline(always)]
fn dcache_clean_invalidate_line_by_pa_instr(paddr: u64) {
    unsafe {
        core::arch::asm!(
            ".long 0x02b5000b",
            in("a0") paddr,
            options(nostack)
        );
    }
}

/// Clean one L1 dcache line by physical address (dcache.cpal1 a0).
///
/// Binary: `0b0000001_01000_rs1_000_00000_0001011`.
#[inline(always)]
fn dcache_clean_line_l1_by_pa(paddr: u64) {
    unsafe {
        core::arch::asm!(
            ".long 0x0285000b",
            in("a0") paddr,
            options(nostack)
        );
    }
}

/// Invalidate one dcache/L2 line by physical address (dcache.ipa a0).
///
/// Binary: `0b0000001_01010_rs1_000_00000_0001011`.
#[inline(always)]
fn dcache_invalidate_line_by_pa_instr(paddr: u64) {
    unsafe {
        core::arch::asm!(
            ".long 0x02a5000b",
            in("a0") paddr,
            options(nostack)
        );
    }
}

/// Clean one L1 dcache line by virtual address (dcache.cval1 / C906 dcache.cva a0).
///
/// Binary: `0b0000001_00100_rs1_000_00000_0001011`.
#[inline(always)]
fn dcache_clean_line_l1_by_va(vaddr: u64) {
    unsafe {
        core::arch::asm!(
            ".long 0x0245000b",
            in("a0") vaddr,
            options(nostack)
        );
    }
}

/// Clean one dcache/L2 line by virtual address (L2 dcache.cva a0).
///
/// Binary: `0b0000001_00101_rs1_000_00000_0001011`.
#[inline(always)]
fn dcache_clean_line_by_va(vaddr: u64) {
    unsafe {
        core::arch::asm!(
            ".long 0x0255000b",
            in("a0") vaddr,
            options(nostack)
        );
    }
}

/// Invalidate one dcache/L2 line by virtual address (dcache.iva a0).
///
/// Binary: `0b0000001_00110_rs1_000_00000_0001011`.
#[inline(always)]
fn dcache_invalidate_line_by_va(vaddr: u64) {
    unsafe {
        core::arch::asm!(
            ".long 0x0265000b",
            in("a0") vaddr,
            options(nostack)
        );
    }
}

/// Clean+invalidate one dcache/L2 line by virtual address (dcache.civa a0).
///
/// Binary: `0b0000001_00111_rs1_000_00000_0001011`.
#[inline(always)]
fn dcache_clean_invalidate_line_by_va(vaddr: u64) {
    unsafe {
        core::arch::asm!(
            ".long 0x0275000b",
            in("a0") vaddr,
            options(nostack)
        );
    }
}

/// Synchronization after cache maintenance (sync.is).
///
/// Encoding from vendor Linux: `.long 0x01b0000b`.
#[inline(always)]
pub fn dcache_sync() {
    unsafe { core::arch::asm!(".long 0x01b0000b") };
}

/// Clean ALL dirty L1 dcache lines, then issue a memory fence.
pub fn dcache_clean_all() {
    dcache_clean_all_instr();
    unsafe { core::arch::asm!("fence iorw, iorw") };
}

/// Invalidate ALL L1 dcache lines, then issue a memory fence.
pub fn dcache_invalidate_all() {
    dcache_invalidate_all_instr();
    unsafe { core::arch::asm!("fence iorw, iorw") };
}

/// Clean + invalidate ALL L1 dcache lines, then issue a memory fence.
pub fn dcache_clean_invalidate_all() {
    dcache_clean_invalidate_all_instr();
    unsafe { core::arch::asm!("fence iorw, iorw") };
}

/// Clean dirty cache lines in a physical address range.
/// Uses checked_add() to avoid address wrap on overflow.
pub fn dcache_clean_range_by_pa(paddr: u64, size: u64) {
    let Some(end) = paddr.checked_add(size) else {
        log::error!("dcache_clean_range_by_pa: address overflow");
        return;
    };
    let mut i = paddr & !(L1_CACHE_BYTES - 1);
    while i < end {
        dcache_clean_line_by_pa_instr(i);
        let Some(next) = i.checked_add(L1_CACHE_BYTES) else {
            break;
        };
        i = next;
    }
    dcache_sync();
}

/// Invalidate cache lines in a physical address range.
pub fn dcache_invalidate_range_by_pa(paddr: u64, size: u64) {
    let Some(end) = paddr.checked_add(size) else {
        log::error!("dcache_invalidate_range_by_pa: address overflow");
        return;
    };
    let mut i = paddr & !(L1_CACHE_BYTES - 1);
    while i < end {
        dcache_invalidate_line_by_pa_instr(i);
        let Some(next) = i.checked_add(L1_CACHE_BYTES) else {
            break;
        };
        i = next;
    }
    dcache_sync();
}

/// Clean+invalidate cache lines in a physical address range.
pub fn dcache_clean_invalidate_range_by_pa(paddr: u64, size: u64) {
    let Some(end) = paddr.checked_add(size) else {
        log::error!("dcache_clean_invalidate_range_by_pa: address overflow");
        return;
    };
    let mut i = paddr & !(L1_CACHE_BYTES - 1);
    while i < end {
        dcache_clean_invalidate_line_by_pa_instr(i);
        let Some(next) = i.checked_add(L1_CACHE_BYTES) else {
            break;
        };
        i = next;
    }
    dcache_sync();
}
