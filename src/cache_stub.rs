//! No-op cache maintenance stubs for non-riscv64 targets.

pub fn dcache_clean_invalidate_all() {
	log::warn!("cache stub called on unsupported arch: dcache_clean_invalidate_all");
}

pub fn dcache_clean_invalidate_range_by_pa(_paddr: usize, _size: usize) {
	log::warn!("cache stub called on unsupported arch: dcache_clean_invalidate_range_by_pa");
}

pub fn dcache_clean_invalidate_line_by_va(_vaddr: usize) {
	log::warn!("cache stub called on unsupported arch: dcache_clean_invalidate_line_by_va");
}