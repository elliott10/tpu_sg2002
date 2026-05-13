# CVI TPU / Ion DMA Buffer Dcache 一致性 Bug 修复

## 问题现象

在 sg2002 开发板（CV181x，玄铁 C906 CPU）上运行 StarryOS，yolov8n TPU 推理通过 `cvi-tpu` 和 `ion` 驱动失败：

- `arraybase[0..4]=[0x0, 0x0, 0x0, 0x0]` — DMA 命令缓冲区头部全零
- TDMA `int_status=0x600`（错误）而非 `0x1`（EOD 正常完成）
- `sync_status` 仅完成 323/2680 个描述符
- `CVI_NN_Forward` 报告失败

相同的 yolov8n 二进制程序在 Linux 内核的厂商 TPU 驱动下运行正常。

## 根因分析

存在两个相互关联的 Bug。

### Bug 1：使用了错误的 cache 指令 —— `dcache.cva`/`dcache.iva`（按虚拟地址操作）无法跨越 VA 别名边界

在 C906 上，ion 缓冲区对同一块物理内存有**两个不同的虚拟地址映射**：

| 上下文 | 虚拟地址 | 物理地址 |
|---|---|---|
| 用户空间（mmap） | `0xcea000` | `0x85bf0000` |
| 内核（phys_to_virt） | `0xffffffc085bf0000` | `0x85bf0000` |

数据流程如下：

1. 用户空间通过 mmap 的虚拟地址（`0xcea000+offset`）写入 DMA 描述符和 arraybase
2. 写操作命中 dcache，脏数据以**用户空间 VA** 为标记缓存在 dcache 中
3. 内核调用 `dcache.cva(kernel_va)` 尝试将脏数据刷回内存
4. `dcache.cva` 仅 flush 以**内核 VA** 为索引/标记的 dcache 行
5. 用户空间写入的脏数据仍在另一条 dcache 行中（不同的 set/way）
6. 内核从内核 VA 读取到全零 —— 数据从未到达内存

`dcache.cva`（按虚拟地址 Clean）只操作传入 VA 对应的 dcache 行。在 C906 的 dcache（虚拟索引）上，内核 VA 和用户 VA 可能映射到**不同的 cache 组**，因此 `cva(kernel_va)` 无法写回通过 `user_va` 写入的脏数据。

修复方案：改用 **`dcache.call`（Clean ALL）**，它会 flush 所有脏 dcache 行，不区分是由哪个 VA 写入的。

### Bug 2：`dcache.call` / `dcache.ciall` / `dcache.iall` 指令编码错误

原始代码在 `.insn r` 指令中猜测了 rs2 字段的值（8、9、10）。根据 C906 手册，实际编码如下：

| 指令 | 二进制编码（bits 31..0） | funct7 | rs2 |
|---|---|---|---|
| `dcache.cva rs1` | `0000001_00100_rs1_000_00000_0001011` | 1 | 4 |
| `dcache.iva rs1` | `0000001_00110_rs1_000_00000_0001011` | 1 | 6 |
| `dcache.call` | `0000000_00001_00000_000_00000_0001011` | **0** | **1** |
| `dcache.iall` | `0000000_00010_00000_000_00000_0001011` | **0** | **2** |
| `dcache.ciall` | `0000000_00011_00000_000_00000_0001011` | **0** | **3** |

关键差异：
- 按 VA 操作的指令（`cva`/`iva`）使用 `funct7=1`；全 dcache 操作的指令（`call`/`iall`/`ciall`）使用 `funct7=0`
- `dcache.call` 的 rs2=**1**（不是 8），`dcache.iall` 的 rs2=**2**（不是 10），`dcache.ciall` 的 rs2=**3**（不是 9）

T-Head 汇编器 `.insn r` 格式为：`.insn r opcode, funct3, funct7, rd, rs1, rs2`。注意参数顺序是 **funct3 在 funct7 前面**（不是反过来）。

错误编码产生了 `0x0280000b`（funct7=1, rs2=8），而非正确的 `0x0010000b`（funct7=0, rs2=1）—— 这是一条完全不同的（可能为 NOP 或未定义的）自定义指令，对 dcache 没有任何效果。

## 修复内容

### 涉及的文件

| 文件 | 变更 |
|---|---|
| `tpu_sg2002/src/cache.rs` | **新增**：C906 dcache 维护操作的封装 |
| `tpu_sg2002/src/lib.rs` | 导出 `cache` 模块 |
| `tpu_sg2002/src/device.rs` | `run_dmabuf()` 入口处调用 `cache::flush_all()` |
| `os/StarryOS/kernel/src/pseudofs/dev/cvi_tpu.rs` | 移除本地 cache 指令定义，改用 crate 中的 `cache` 模块 |

### 修改 1：新增 `cache.rs` —— C906 dcache 维护操作

将 dcache 指令封装放入 `tpu_sg2002` crate 中，使其可被任何使用该 crate 的操作系统复用：

```rust
// tpu_sg2002/src/cache.rs

/// Clean ALL dirty L1 dcache lines (dcache.call)
pub unsafe fn dcache_call() {
    core::arch::asm!(".insn r 0x0b, 0, 0, x0, x0, x1");
}

/// Clean + invalidate ALL L1 dcache lines (dcache.ciall)
pub unsafe fn dcache_ciall() {
    core::arch::asm!(".insn r 0x0b, 0, 0, x0, x0, x3");
}

/// Clean ALL dirty L1 dcache lines, then memory fence
pub fn flush_all() {
    unsafe {
        dcache_call();
        core::arch::asm!("fence iorw, iorw");
    }
}

/// Clean + invalidate ALL L1 dcache lines, then memory fence
pub fn flush_inv_all() {
    unsafe {
        dcache_ciall();
        core::arch::asm!("fence iorw, iorw");
    }
}
```

### 修改 2：从按 VA 的 cache 操作改为全 dcache 操作

修改前（错误 —— 按 VA 操作无法命中用户空间别名写入的脏数据）：

```rust
fn flush_dcache_range(start_va: usize, size: usize) {
    // 循环遍历 cache 行
    unsafe { dcache_cva(addr) };  // 按虚拟地址 Clean —— 无法命中用户空间别名
    // ...
    unsafe { core::arch::asm!("fence iorw, iorw") };
}

fn inv_dcache_range(start_va: usize, size: usize) {
    // 循环遍历 cache 行
    unsafe { dcache_iva(addr) };  // 按虚拟地址 Invalidate —— 同样的别名问题
    // ...
    unsafe { core::arch::asm!("fence iorw, iorw") };
}
```

修改后（正确 —— 全 dcache 操作覆盖所有 VA 别名）：

```rust
fn dma_sync_for_device(&self, _paddr: u64, _size: usize) {
    cache::flush_all();      // dcache.call — 清所有脏 dcache 行
}

fn dma_sync_for_cpu(&self, _paddr: u64, _size: usize) {
    cache::flush_inv_all();  // dcache.ciall — 清并无效所有 dcache 行
}
```

### 修改 3：按 C906 手册修正指令编码

修改前（rs2 和 funct7 均错误）：

```rust
unsafe fn dcache_call() {
    core::arch::asm!(".insn r 0x0b, 0, 1, x0, x0, x8");   // rs2=8, funct7=1 → 错误
}
unsafe fn dcache_ciall() {
    core::arch::asm!(".insn r 0x0b, 0, 1, x0, x0, x9");   // rs2=9, funct7=1 → 错误
}
```

修改后（按 C906 手册编码）：

```rust
unsafe fn dcache_call() {
    core::arch::asm!(".insn r 0x0b, 0, 0, x0, x0, x1");   // rs2=1, funct7=0 → dcache.call
}
unsafe fn dcache_ciall() {
    core::arch::asm!(".insn r 0x0b, 0, 0, x0, x0, x3");   // rs2=3, funct7=0 → dcache.ciall
}
```

### 修改 4：各调用点统一使用全 dcache 操作

| 函数 | 修改前 | 修改后 |
|---|---|---|
| `dma_sync_for_device` | `flush_dcache_range(va, size)`（cva 循环） | `cache::flush_all()`（dcache.call） |
| `dma_sync_for_cpu` | `inv_dcache_range(va, size)`（iva 循环） | `cache::flush_inv_all()`（dcache.ciall） |
| `submit_dmabuf`（读 header 前 flush） | `flush_dcache_range(va, size)` | `cache::flush_all()` |
| `run_dmabuf`（驱动层入口） | 无 flush | `cache::flush_all()` |

## 修复结果

修复后，yolov8n 推理完全正常运行：

```
arraybase[0..4]=[0x85c76000,0x8582e000,0x0,0x85fab000]     ← arraybase 正确可见
wait_tdma_done: int triggered, int_status=0x1                ← TDMA_INT_EOD（正常完成）
sync_status=0xa780a78, tdma_done=2680                        ← 全部 2680 个描述符完成
run_dmabuf: completed
CVI_NN_Forward Succeed...
1 objects are detected                                        ← 检测到目标
```

## 经验总结

1. **VA 别名缓冲区在虚拟索引 dcache 上的一致性问题**：当同一块物理内存通过不同虚拟地址映射（用户空间 mmap 与内核 `phys_to_virt`）时，按虚拟地址操作的 cache 指令（`dcache.cva`/`dcache.iva`）可能无法触及通过另一个 VA 写入的脏 cache 行。应使用 `dcache.call`/`dcache.ciall`/`dcache.iall`（全 dcache 操作）来处理所有别名。

2. **务必对照手册验证自定义指令编码**：C906 自定义 cache 指令分为两组，`funct7` 值不同。按 VA 操作的指令使用 `funct7=1`；全 dcache 操作的指令使用 `funct7=0`。不查手册猜测 rs2 字段会产生错误的（可能是空操作）指令，且**静默失败**，难以排查。

3. **`.insn r` 参数顺序**：T-Head 汇编器的格式为 `.insn r opcode, funct3, funct7, rd, rs1, rs2`，注意 funct3 在 funct7 前面。顺序写反会产生完全不同的指令。

---

# TPU / Ion 驱动优化建议

以下是在修复过程中发现的可优化项，按优先级和难度排列。

## 1. 性能：`dcache.call`（全 dcache flush）开销过大

### 现状

当前所有 cache 同步路径均使用 `dcache.call`/`dcache.ciall`（全 dcache 操作）。C906 L1 dcache 为 32KB 或 64KB，每次调用都要遍历所有 cache 行，而实际需要 flush 的数据可能只有几 KB。

以一次 yolov8n 推理为例，涉及的 cache sync 调用链：

```
INVLD model(fd=6)        → dcache.ciall (全 dcache)
FLUSH model(fd=6)        → dcache.call  (全 dcache)
INVLD dmabuf(fd=7)       → dcache.ciall (全 dcache)
FLUSH dmabuf(fd=7)       → dcache.call  (全 dcache)
INVLD shared(fd=5)       → dcache.ciall (全 dcache)
INVLD coeff(fd=8)        → dcache.ciall (全 dcache)
INVLD output(fd=9)       → dcache.ciall (全 dcache)
INVLD neuron(fd=10)      → dcache.ciall (全 dcache)
FLUSH coeff(fd=8)        → dcache.call  (全 dcache)
submit_dmabuf flush      → dcache.call  (全 dcache)
run_dmabuf flush         → dcache.call  (全 dcache)
INVLD output(fd=9)       → dcache.ciall (全 dcache)
INVLD neuron(fd=10)      → dcache.ciall (全 dcache)
```

共约 13 次全 dcache 操作，总开销约为 `13 × 32KB = 416KB` 的 cache 行遍历。

### 优化方案

**使用 `dcache.cpa`（按物理地址 Clean）/ `dcache.ipa`（按物理地址 Invalidate）替代全 dcache 操作**。

C906 手册定义了按物理地址操作的 cache 指令：

| 指令 | 二进制编码 | funct7 | rs2 |
|---|---|---|---|
| `dcache.cpa rs1` | `0000001_00101_rs1_000_00000_0001011` | 1 | 5 |
| `dcache.ipa rs1` | `0000001_00111_rs1_000_00000_0001011` | 1 | 7 |
| `dcache.cipa rs1` | `0000001_01000_rs1_000_00000_0001011` | 1 | 8 |

按物理地址操作的优势：不受 VA 别名影响，且只操作目标地址范围对应的 cache 行，无需遍历整个 dcache。

实现方式：将 `dma_sync_for_device`/`dma_sync_for_cpu` 改为循环调用 `dcache.cpa`/`dcache.ipa`，以**物理地址**为参数，而非虚拟地址或全 dcache。

**预期收益**：cache sync 开销从 O(dcache_size) 降低为 O(buffer_size)，对于小缓冲区（如 134KB 的 output buffer）可减少 ~75% 的开销。

## 2. 性能：减少不必要的 cache sync 调用

### 现状

当前实现中，每次 ioctl cache sync 都无条件执行全 dcache 操作。但有些场景下 sync 是冗余的：

- 用户空间在 mmap 后立即调用 INVLD + FLUSH，但此时缓冲区还没有数据（用户空间尚未写入）
- `dma_sync_for_device`（FLUSH）在用户空间写入后、内核提交 TPU 前调用，这是必要的
- `dma_sync_for_cpu`（INVLD）在 TPU 完成后、用户空间读取前调用，也是必要的
- 但连续对多个缓冲区的 INVLD 调用可以合并为一次

### 优化方案

1. **延迟 flush**：在 `submit_dmabuf` 中统一做一次 `flush_all()`，而非每个 ioctl FLUSH 都单独做。移除 `cache_sync_paddr`/`cache_sync_fd` 中对 FLUSH 的实际执行，仅在 `submit_dmabuf` 入口处执行一次。

2. **批量 invalidate**：连续的 INVLD ioctl 可以记个标记，在用户空间真正读取数据前（或 wait_dmabuf 返回时）统一做一次 `flush_inv_all()`。

3. **缓冲区状态跟踪**：为每个 ion buffer 增加 `dirty_by_user` / `dirty_by_device` 状态标记，仅在确实有脏数据时执行 flush。

## 3. 正确性 / 性能：ion mmap 应使用 uncached 映射

### 现状

当前 ion buffer 的 mmap 使用**缓存的线性映射**（`Backend::new_linear`），且 DMA 分配时 `MappingFlags::UNCACHED` 标志在 C906 上被忽略（`cpu_addr == phys_to_virt(bus_addr)`，所有 DRAM 访问都经过 dcache）。

这导致每次 DMA 传输前后都需要软件 cache 维护操作。

### 优化方案

**在 MMU 页表中将 ion buffer 映射为 uncached（Strongly Ordered / Device 属性）**。

RISC-V Sv39 的 PTE 支 through PBMT 字段（Svpbmt 扩展）或自定义属性位。将 ion buffer 的用户空间 mmap 页表项设置为 uncached 后：
- CPU 的 load/store 直接访问 DRAM，不经过 dcache
- 不再需要软件 `dcache.call`/`dcache.ciall` 操作
- TPU DMA 和 CPU 看到的数据始终一致

**代价**：CPU 访问速度降低（每次 load/store 都要访问 DRAM），但对于 TPU 使用场景（CPU 只写描述符，TPU 做大量数据搬运），影响很小。

**实现要点**：修改 `mmap.rs` 中 ion buffer 的 `Backend` 创建，使用 uncached 页表属性。需要确认 C906/Sv39 对 uncached 映射的支持。

## 4. 正确性：`handle_import` 实现不完整

### 现状

`IonDevice::handle_import` 只是简单地将 fd 当作 handle 返回，没有实际的安全检查：

```rust
fn handle_import(&self, user_ptr: usize) -> VfsResult<usize> {
    let fd_data = unsafe { ptr::read(user_ptr as *const IonFdData) };
    let handle = IonHandle(fd_data.fd as u32);  // 直接把 fd 当 handle
    // ...
}
```

### 优化方案

正确的 `import` 应该：
1. 通过 fd 查找对应的 `IonBufferFile`
2. 验证该 fd 确实指向一个有效的 ion buffer
3. 获取该 buffer 的 handle
4. 增加引用计数
5. 返回 handle

## 5. 健壮性：`handle_free` 使用 handle 而非 fd 释放

### 现状

Linux ion 驱动的 `ION_IOC_FREE` 传入的是 handle（由 `ION_IOC_ALLOC` 返回），但用户空间实际使用 fd 来操作缓冲区。当用户空间 close(fd) 时，ion buffer 不会自动释放。

当前实现中，用户空间需要显式调用 `ION_IOC_FREE` 传入 handle 来释放。如果用户忘记调用，ion buffer 会泄漏。

### 优化方案

1. **fd 关联自动释放**：当 ion buffer 的 fd 被 close 时，自动减少引用计数，引用计数归零时释放 buffer。
2. **在 `IonBufferFile::drop` 中触发释放**：将 buffer handle 保存在 `IonBufferFile` 中，drop 时自动调用 `buffer_manager.unregister_buffer`。

## 6. 健壮性：`IonAllocData` 缺少用户空间指针安全校验

### 现状

所有 ioctl handler 直接使用 `ptr::read(user_ptr as *const T)` 读取用户空间数据，没有校验指针合法性：

```rust
fn handle_alloc(&self, user_ptr: usize) -> VfsResult<usize> {
    let alloc_data = unsafe { ptr::read(user_ptr as *const IonAllocData) };
    // ...
}
```

如果用户空间传入非法地址（如 NULL、未映射地址），会导致内核 panic。

### 优化方案

1. 使用 `copy_from_user` 风格的安全读取函数，先验证用户空间地址是否在合法的用户空间范围内
2. 在 ioctl 入口处统一做 `user_ptr` 范围检查（用户空间地址应小于 `0x0001000000000000`，即低于内核空间起始地址）
3. 对 `IonAllocData` 等结构体做字段合法性校验（如 `len` 不为 0、`heap_id_mask` 包含合法的堆类型等）

## 7. 架构：TPU ioctl 结构体和命令号定义重复

### 现状

TPU 的 ioctl 参数结构体（`CviSubmitDmaArg`、`CviCacheOpArg` 等）和命令号（`CVITPU_SUBMIT_DMABUF` 等）在两个地方重复定义：

- `os/StarryOS/kernel/src/pseudofs/dev/cvi_tpu.rs` — 内核驱动层
- `tpu_sg2002/src/ioctrl.rs` — TPU crate 层

两边的定义需要手动保持一致。

### 优化方案

1. 在 `tpu_sg2002` crate 中统一定义所有 ioctl 结构体和命令号
2. `cvi_tpu.rs` 直接 `use tpu_sg2002::ioctrl::*` 引用
3. 将 `cvi_tpu.rs` 中的 ioctl 命令构造逻辑（`iow`/`iowr` 宏）也移入 crate

## 8. 架构：`tpu_sg2002` 的 `KernelFns` trait 中 `dma_sync_*` 可提供默认实现

### 现状

`dma_sync_for_device` / `dma_sync_for_cpu` 是 `KernelFns` trait 的方法，默认实现为空。每个 OS 集成层都必须自己实现 cache sync 逻辑。

但 C906 的 cache sync 逻辑（`dcache.call`/`dcache.ciall`）已经在 `cache` 模块中实现。

### 优化方案

为 `dma_sync_for_device` / `dma_sync_for_cpu` 提供基于 `cache` 模块的默认实现：

```rust
impl KernelFns for MyKernelFns {
    // 不需要覆写 dma_sync_for_device/dma_sync_for_cpu
    // 默认实现已调用 cache::flush_all() / cache::flush_inv_all()
}
```

当目标平台为 `riscv64` 时，默认实现使用 C906 dcache 指令；其他架构编译为空操作。

## 9. 性能：`IonBufferManager` 全局锁粒度太粗

### 现状

`IonBufferManager` 使用单个 `Mutex<BTreeMap<...>>` 保护所有缓冲区操作。每次 alloc、free、get、mmap 都要获取同一把锁。

### 优化方案

1. 使用 `RwLock` 替代 `Mutex`：读操作（`get_buffer`）并发执行，写操作（`register`/`unregister`）独占
2. 使用 `DashMap` 或分片锁：按 handle 范围分片，减少锁竞争
3. 短期优化：在 TPU 推理的 hot path 上缓存已知的 buffer handle → Arc 映射，避免每次 ioctl 都查全局表

## 10. 功能：缺少 ion buffer 的 `sync_read` / `sync_write` ioctl

### 现状

Linux ion 驱动提供 `ION_IOC_SYNC` 接口，允许用户空间显式触发 cache sync。当前实现通过 TPU 的 `cache_sync_paddr`/`cache_sync_fd` 间接实现，但这意味着 ion buffer 的 cache sync 与 TPU 驱动耦合在一起。

### 优化方案

在 ion 驱动中添加 `ION_IOC_SYNC` 支持：

```rust
ION_IOC_SYNC => {
    let sync_data = unsafe { ptr::read(user_ptr as *const IonSyncData) };
    cache::flush_all();  // 或按地址范围 flush
    Ok(0)
}
```

这样非 TPU 的 DMA 设备也能使用 ion buffer 的 cache sync 功能。

## 优化优先级总结

| 优先级 | 项目 | 难度 | 预期收益 |
|---|---|---|---|
| **高** | 1. 使用 `dcache.cpa`/`dcache.ipa` 替代全 dcache | 中 | 显著减少 cache sync 开销 |
| **高** | 3. ion mmap 使用 uncached 映射 | 中 | 消除所有软件 cache sync |
| **高** | 6. ioctl 用户空间指针安全校验 | 低 | 防止内核 panic |
| 中 | 2. 减少不必要的 cache sync 调用 | 低 | 减少约 50% 的 sync 调用 |
| 中 | 5. fd 关联自动释放 ion buffer | 中 | 防止内存泄漏 |
| 中 | 7. 消除 ioctl 定义重复 | 低 | 减少维护负担 |
| 中 | 8. `dma_sync_*` 提供默认实现 | 低 | 简化 OS 集成 |
| 低 | 4. 完善 `handle_import` | 低 | 功能完整性 |
| 低 | 9. `IonBufferManager` 锁粒度优化 | 中 | 多线程并发性能 |
| 低 | 10. ion buffer 独立 sync ioctl | 低 | 通用性 |
