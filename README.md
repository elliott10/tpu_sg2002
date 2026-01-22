# SG2002 TPU Device Driver

SG2002 TPU 设备的Rust驱动。
使用 Rust 最小化设备层实现，去除操作系统内核依赖，保留硬件操作逻辑，便于在裸机或自研RustOS上集成运行。

## 特性

- **KernelFns 抽象层**：隔离系统相关能力（日志、时间、时钟控制、缓存同步）
- **硬件操作**：TDMA/TIU 寄存器访问与控制流程
- **DMA 缓冲区执行**：支持描述符模式和 PIO 模式
- **PMU 性能监控**：支持 TPU 性能数据采集
- **挂起/恢复**：支持电源管理
- **结构对齐**：IOCTL 结构体使用 `#[repr(C)]` 保证 ABI 兼容

## 代码结构

```
src/
├── lib.rs          # 库入口，类型导出，TpuError 定义
├── types.rs        # 数据类型 (DmaHeader, CpuSyncDesc, TpuConfig, TpuTdmaPioInfo)
├── device.rs       # TPU 设备核心实现 (TpuDevice)
├── kernel_fns.rs   # 内核函数抽象 trait (KernelFns)
├── platform.rs     # 平台相关结构 (TdmaReg, TpuRegBackup, 状态解析)
├── pmu.rs          # PMU 性能监控 (TpuPmu, PmuSummary)
├── registers.rs    # TDMA/TIU 硬件寄存器常量
└── ioctrl.rs       # IOCTL 参数结构定义
```

## 调用流程

本库的 API 设计参照 Linux 驱动模块的生命周期：

### Linux 驱动 vs Rust 库对照

| Linux 驱动阶段 | Linux 函数 | Rust 库对应方法 |
|---------------|-----------|----------------|
| 模块探测 | `cvi_tpu_probe()` | `TpuDevice::new()` + `probe_setting()` |
| 设备打开 | `cvi_tpu_open()` → `platform_tpu_open()` | `open()` |
| 推理前初始化 | `platform_tpu_init()` | `platform_init()` |
| 执行 DMA 缓冲区 | `platform_run_dmabuf()` | `run_dmabuf()` |
| 执行 PIO 传输 | `platform_run_pio()` | `run_pio()` |
| 推理后清理 | `platform_tpu_deinit()` | `platform_deinit()` |
| 超时复位 | `platform_tpu_reset()` | `reset()` |
| 中断处理 | `platform_tdma_irq()` | `irq_handle()` / `clear_interrupt()` |
| 挂起 | `cvi_tpu_suspend()` → `platform_tpu_suspend()` | `suspend()` |
| 恢复 | `cvi_tpu_resume()` → `platform_tpu_resume()` | `resume()` |
| 模块移除 | `cvi_tpu_remove()` | (由调用者管理资源释放) |

### RustOS 集成调用流程

```
┌─────────────────────────────────────────────────────────────┐
│                     RustOS TPU 驱动初始化                     │
├─────────────────────────────────────────────────────────────┤
│                                                             │
│  1. 系统启动 / 设备树解析                                      │
│     ├── 获取 TDMA 寄存器基地址 (如 0x0C00_0000)               │
│     ├── 获取 TIU 寄存器基地址 (如 0x0C01_0000)                │
│     └── 获取中断号                                           │
│                                                             │
│  2. 创建设备实例 (对应 probe)                                 │
│     └── TpuDevice::new(tdma_base, tiu_base, config, kfns)   │
│     └── tpu.probe_setting()                                 │
│                                                             │
│  3. 注册中断处理函数                                          │
│     └── 在中断上下文调用 tpu.irq_handle()                     │
│                                                             │
└─────────────────────────────────────────────────────────────┘
                              │
                              ▼
┌─────────────────────────────────────────────────────────────┐
│                     应用程序打开设备                           │
├─────────────────────────────────────────────────────────────┤
│                                                             │
│  4. 打开设备 (首次使用)                                       │
│     └── tpu.open()                                          │
│                                                             │
└─────────────────────────────────────────────────────────────┘
                              │
                              ▼
┌─────────────────────────────────────────────────────────────┐
│                       执行推理任务                            │
├─────────────────────────────────────────────────────────────┤
│                                                             │
│  5. 推理前初始化                                              │
│     └── tpu.platform_init()                                 │
│         ├── enable_clocks()  // KernelFns                   │
│         └── reset()                                         │
│                                                             │
│  6. 执行推理 (二选一)                                         │
│     ├── DMA 描述符模式:                                      │
│     │   └── tpu.run_dmabuf(paddr, &header, &descs)          │
│     │       ├── set_array_base()                            │
│     │       ├── resync_cmd_id()                             │
│     │       ├── program_tiu_descriptor()                    │
│     │       ├── program_tdma_descriptor()                   │
│     │       ├── wait_tdma_done()                            │
│     │       └── poll_cmdbuf_done()                          │
│     │                                                       │
│     └── PIO 直接传输模式:                                    │
│         └── tpu.run_pio(&pio_info)                          │
│             ├── resync_cmd_id()                             │
│             ├── set_tdma_pio()                              │
│             └── wait_tdma_done()                            │
│                                                             │
│  7. 推理后清理                                               │
│     ├── 成功: tpu.platform_deinit()                         │
│     └── 超时: tpu.reset()                                   │
│                                                             │
└─────────────────────────────────────────────────────────────┘
                              │
                              ▼
┌─────────────────────────────────────────────────────────────┐
│                       电源管理 (可选)                         │
├─────────────────────────────────────────────────────────────┤
│                                                             │
│  8. 系统挂起                                                 │
│     └── tpu.suspend()                                       │
│         ├── 备份寄存器状态                                   │
│         └── disable_clocks()                                │
│                                                             │
│  9. 系统恢复                                                 │
│     └── tpu.resume()                                        │
│         ├── enable_clocks()                                 │
│         └── 恢复寄存器状态                                   │
│                                                             │
└─────────────────────────────────────────────────────────────┘
```

### 完整示例代码

```rust
use core::ptr::NonNull;
use tpu_sg2002::{
    KernelFns, LogLevel, PhysAddr, TimeStamp,
    TpuConfig, TpuDevice, TpuError,
    DmaHeader, CpuSyncDesc, TpuTdmaPioInfo,
};

// 1. 实现 KernelFns trait
struct MyKernelFns {
    // 可包含时钟控制器、复位控制器的引用
}

impl KernelFns for MyKernelFns {
    fn sleep_ms(&self, ms: u32) {
        // 实现毫秒级延时
    }
    
    fn now_us(&self) -> TimeStamp {
        // 返回微秒级单调时间戳
        0
    }
    
    fn log(&self, level: LogLevel, msg: &str) {
        // 日志输出
    }
    
    fn enable_clocks(&self) {
        // 使能 clk_tpu_axi, clk_tpu_fab
    }
    
    fn disable_clocks(&self) {
        // 关闭 TPU 时钟
    }
    
    fn reset(&self) {
        // 触发 res_tdma, res_tpu, res_tpusys 复位
    }
    
    fn dma_sync_for_device(&self, paddr: PhysAddr, size: usize) {
        // 刷新 CPU cache 到内存 (DMA_TO_DEVICE)
    }
    
    fn dma_sync_for_cpu(&self, paddr: PhysAddr, size: usize) {
        // 使 CPU cache 无效化 (DMA_FROM_DEVICE)
    }
}

// 2. 设备探测阶段 (probe)
fn tpu_probe() -> Result<TpuDevice<MyKernelFns>, TpuError> {
    // 从设备树获取寄存器地址
    let tdma_base = NonNull::new(0x0C00_0000 as *mut u8).unwrap();
    let tiu_base = NonNull::new(0x0C01_0000 as *mut u8).unwrap();
    
    let config = TpuConfig {
        pmu_buf_size: 0,      // PMU 缓冲区大小，0 表示禁用
        pmu_buf_paddr: 0,     // PMU 缓冲区物理地址
    };
    
    let kfns = MyKernelFns { /* ... */ };
    
    let mut tpu = TpuDevice::new(tdma_base, tiu_base, config, kfns);
    tpu.probe_setting();
    
    Ok(tpu)
}

// 3. 中断处理函数
fn tpu_irq_handler(tpu: &mut TpuDevice<MyKernelFns>) {
    let status = tpu.irq_handle();
    // 根据 status 处理中断
}

// 4. 执行推理任务
fn run_inference(
    tpu: &mut TpuDevice<MyKernelFns>,
    dmabuf_paddr: PhysAddr,
    header: &DmaHeader,
    descs: &[CpuSyncDesc],
) -> Result<(), TpuError> {
    // 初始化
    tpu.platform_init()?;
    
    // 执行
    let result = tpu.run_dmabuf(dmabuf_paddr, header, descs);
    
    // 清理
    match result {
        Ok(()) => {
            tpu.platform_deinit();
            Ok(())
        }
        Err(TpuError::Timeout) => {
            tpu.reset()?;
            Err(TpuError::Timeout)
        }
        Err(e) => {
            tpu.platform_deinit();
            Err(e)
        }
    }
}

// 5. 电源管理
fn tpu_suspend(tpu: &mut TpuDevice<MyKernelFns>) -> Result<(), TpuError> {
    tpu.suspend()
}

fn tpu_resume(tpu: &mut TpuDevice<MyKernelFns>) -> Result<(), TpuError> {
    tpu.resume()
}
```

## KernelFns Trait

实现此 trait 以适配不同运行环境：

```rust
pub trait KernelFns {
    /// 毫秒级睡眠
    fn sleep_ms(&self, ms: u32);
    
    /// 获取微秒级单调时间戳
    fn now_us(&self) -> TimeStamp;
    
    /// 日志输出
    fn log(&self, level: LogLevel, msg: &str);
    
    /// 使能 TPU 时钟（可选）
    fn enable_clocks(&self) {}
    
    /// 关闭 TPU 时钟（可选）
    fn disable_clocks(&self) {}
    
    /// 复位 TPU 硬件（可选）
    fn reset(&self) {}
    
    /// DMA 缓存同步（可选）
    fn dma_sync_for_device(&self, _paddr: PhysAddr, _size: usize) {}
    fn dma_sync_for_cpu(&self, _paddr: PhysAddr, _size: usize) {}
}
```


## 编译

```bash
cargo build --target=riscv64gc-unknown-none-elf
```

## 参考

- 原始 C 驱动的Linux 内核版本：5.10.4
- HAL 实现：`hal/mars`（Mars 平台）
- 设备树兼容字符串：`cvitek,tpu`

## SG2002 硬件信息

| 资源 | 描述 |
|------|------|
| TDMA 寄存器 | 设备树 `tdma` 资源 |
| TIU 寄存器 | 设备树 `tiu` 资源 |
| 中断 | 平台中断 1 (TDMA) |
| 时钟 | `clk_tpu_axi`, `clk_tpu_fab` |
| 复位 | `res_tdma`, `res_tpu`, `res_tpusys` |

## 说明

- 需要实现 `KernelFns` trait 以提供平台相关功能
- `run_dmabuf` 实现了 `hal/mars` 的核心提交流程
- 该库不包含 Linux 设备模型与中断注册逻辑，由 RustOS 操作系统驱动框架提供
- 不支持 TEE (安全执行环境) 