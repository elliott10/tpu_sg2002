# SG2002 TPU 架构分析文档

## 目录
1. [概述](#1-概述)
2. [TPU 硬件架构](#2-tpu-硬件架构)
3. [软件架构](#3-软件架构)
4. [Linux 驱动接口](#4-linux-驱动接口)
5. [驱动初始化流程](#5-驱动初始化流程)
6. [TPU 任务提交流程](#6-tpu-任务提交流程)
7. [计算执行流程](#7-计算执行流程)
8. [内存管理](#8-内存管理)
9. [中断处理机制](#9-中断处理机制)
10. [电源管理](#10-电源管理)
11. [性能监控 (PMU)](#11-性能监控-pmu)
12. [寄存器定义](#12-寄存器定义)
13. [用户空间接口](#13-用户空间接口)
14. [开发指南](#14-开发指南)

---

## 1. 概述

SG2002 是 Sophgo (算能) 推出的一款 RISC-V SoC 芯片，内置自研 TPU (Tensor Processing Unit) 用于神经网络加速。该 TPU 基于 CV181x 系列架构设计，具有高效的神经网络推理能力。

### 1.1 主要特性
- 自研 TPU 核心，支持 INT8/BF16 数据格式
- TDMA (Tensor DMA) 引擎用于高效数据搬运
- TIU (Tensor Instruction Unit) 执行张量计算
- 支持 descriptor 模式和 PIO 模式
- 集成 PMU (Performance Monitoring Unit)
- 支持 Linux 电源管理 (suspend/resume)
- 支持 TEE (Trusted Execution Environment) 安全模式

### 1.2 驱动文件结构
```
osdrv/interdrv/tpu/
├── common/
│   ├── cvi_tpu_interface.c    # 主驱动接口实现
│   ├── cvi_tpu_interface.h    # 驱动接口头文件
│   └── cvi_regcpu.h           # CPU 描述符结构定义
├── hal/cv181x/
│   ├── tpu_platform.c         # 平台相关硬件控制
│   ├── tpu_platform.h         # 平台接口定义
│   ├── tpu_pmu.c              # 性能监控单元实现
│   ├── tpu_pmu.h              # PMU 接口定义
│   ├── reg_tdma.h             # TDMA 寄存器定义
│   └── reg_tiu.h              # TIU 寄存器定义
├── scripts/
│   ├── load_tpu.sh            # 加载驱动脚本
│   ├── unload_tpu.sh          # 卸载驱动脚本
│   └── test.c                 # 测试程序
└── Makefile
```

---

## 2. TPU 硬件架构

### 2.1 核心组件

SG2002 TPU 由以下核心组件构成：

```
┌─────────────────────────────────────────────────────────────┐
│                        SG2002 SoC                           │
│  ┌─────────────────────────────────────────────────────┐    │
│  │                      TPU Subsystem                   │    │
│  │  ┌───────────┐    ┌───────────┐    ┌───────────┐    │    │
│  │  │    TIU    │    │   TDMA    │    │    PMU    │    │    │
│  │  │ (Tensor   │    │ (Tensor   │    │(Performance│   │    │
│  │  │Instruction│    │   DMA)    │    │ Monitor)  │    │    │
│  │  │   Unit)   │    │           │    │           │    │    │
│  │  └─────┬─────┘    └─────┬─────┘    └───────────┘    │    │
│  │        │                │                            │    │
│  │        └────────┬───────┘                            │    │
│  │                 │                                    │    │
│  │        ┌────────▼────────┐                           │    │
│  │        │  Local Memory   │                           │    │
│  │        │   (片上SRAM)    │                           │    │
│  │        └────────┬────────┘                           │    │
│  └─────────────────┼────────────────────────────────────┘    │
│                    │                                         │
│           ┌────────▼────────┐                                │
│           │  System Bus     │                                │
│           └────────┬────────┘                                │
│                    │                                         │
│           ┌────────▼────────┐                                │
│           │   DDR Memory    │                                │
│           │ (Global Memory) │                                │
│           └─────────────────┘                                │
└─────────────────────────────────────────────────────────────┘
```

### 2.2 TIU (Tensor Instruction Unit)

TIU 是 TPU 的核心计算单元，负责执行神经网络中的各类张量运算：
- 卷积运算 (Convolution)
- 矩阵乘法 (Matrix Multiplication)
- 激活函数 (Activation)
- 池化运算 (Pooling)
- 归一化运算 (Normalization)

**TIU 配置参数**：
- Lane 数量: 支持 2/4/8/16/32/64 (SG2002 使用 8 Lane)
- Array 模式: 支持 1/2 array 配置

### 2.3 TDMA (Tensor DMA)

TDMA 负责数据在以下存储器之间的高效搬运：
- Global Memory (DDR) ↔ Local Memory
- Global Memory ↔ Global Memory (G2G)
- Local Memory ↔ Local Memory (L2L)

**TDMA 特性**：
- 支持 descriptor 模式和 PIO (Programmed I/O) 模式
- 支持 1D/2D 数据传输
- 支持数据格式转换
- 支持数据压缩/解压
- 最大 burst length: 16

### 2.4 内存层次

```
┌─────────────────────────────────────────┐
│            Global Memory (DDR)          │
│         (通过 ArrayBase 寄存器寻址)       │
│  ┌─────────────────────────────────┐    │
│  │  ArrayBase0-7: 8个基地址寄存器   │    │
│  │  用于灵活的内存分段管理           │    │
│  └─────────────────────────────────┘    │
└─────────────────────────────────────────┘
                    ↕ TDMA
┌─────────────────────────────────────────┐
│            Local Memory (SRAM)          │
│         (直接连接 TIU 计算单元)          │
└─────────────────────────────────────────┘
```

---

## 3. 软件架构

### 3.1 软件栈层次

```
┌─────────────────────────────────────────┐
│           User Space Application        │
│         (神经网络推理应用程序)            │
└─────────────────────────────────────────┘
                    │
                    │ ioctl()
                    ▼
┌─────────────────────────────────────────┐
│        /dev/cvi-tpu0 设备节点            │
└─────────────────────────────────────────┘
                    │
                    ▼
┌─────────────────────────────────────────┐
│           TPU Linux Driver              │
│  ┌───────────────────────────────┐      │
│  │   cvi_tpu_interface.c         │      │
│  │   - 设备注册/注销             │      │
│  │   - ioctl 处理               │      │
│  │   - 任务队列管理              │      │
│  └───────────────────────────────┘      │
│  ┌───────────────────────────────┐      │
│  │   tpu_platform.c              │      │
│  │   - 硬件寄存器操作            │      │
│  │   - 中断处理                 │      │
│  │   - descriptor 配置          │      │
│  └───────────────────────────────┘      │
│  ┌───────────────────────────────┐      │
│  │   tpu_pmu.c                   │      │
│  │   - 性能监控配置              │      │
│  └───────────────────────────────┘      │
└─────────────────────────────────────────┘
                    │
                    ▼
┌─────────────────────────────────────────┐
│           TPU Hardware                  │
│      (TIU + TDMA + PMU + Memory)        │
└─────────────────────────────────────────┘
```

### 3.2 核心数据结构

#### 3.2.1 TPU 设备结构体 (`struct cvi_tpu_device`)

```c
struct cvi_tpu_device {
    struct device *dev;              // Linux 设备对象
    struct reset_control *rst_tdma;  // TDMA 复位控制
    struct reset_control *rst_tpu;   // TPU 复位控制
    struct reset_control *rst_tpusys;// TPU 子系统复位控制
    struct clk *clk_tpu_axi;         // TPU AXI 时钟
    struct clk *clk_tpu_fab;         // TPU Fabric 时钟
    dev_t cdev_id;                   // 字符设备 ID
    struct cdev cdev;                // 字符设备对象
    struct completion tdma_done;     // TDMA 完成信号量
    u8 __iomem *tdma_vaddr;          // TDMA 寄存器虚拟地址
    u8 __iomem *tiu_vaddr;           // TIU 寄存器虚拟地址
    int tdma_irq;                    // TDMA 中断号
    struct mutex dev_lock;           // 设备互斥锁
    spinlock_t close_lock;           // 关闭自旋锁
    int use_count;                   // 使用计数
    int running_count;               // 运行计数
    void *private_data;              // 私有数据
    struct cvi_kernel_work kernel_work; // 内核工作队列
};
```

#### 3.2.2 DMA Buffer 头部结构 (`struct dma_hdr_t`)

```c
struct dma_hdr_t {
    uint16_t dmabuf_magic_m;     // Magic Number (0xB5B5)
    uint16_t dmabuf_magic_s;     // 子 Magic
    uint32_t dmabuf_size;        // Buffer 总大小
    uint32_t cpu_desc_count;     // CPU 描述符数量
    uint32_t bd_desc_count;      // TIU 描述符数量
    uint32_t tdma_desc_count;    // TDMA 描述符数量
    uint32_t tpu_clk_rate;       // TPU 时钟频率
    uint32_t pmubuf_size;        // PMU Buffer 大小
    uint32_t pmubuf_offset;      // PMU Buffer 偏移
    // ArrayBase 0-7 地址配置 (低32位 + 高32位)
    uint32_t arraybase_0_L, arraybase_0_H;
    uint32_t arraybase_1_L, arraybase_1_H;
    uint32_t arraybase_2_L, arraybase_2_H;
    uint32_t arraybase_3_L, arraybase_3_H;
    uint32_t arraybase_4_L, arraybase_4_H;
    uint32_t arraybase_5_L, arraybase_5_H;
    uint32_t arraybase_6_L, arraybase_6_H;
    uint32_t arraybase_7_L, arraybase_7_H;
    uint32_t reserve[8];         // 对齐到 128 字节
};
```

#### 3.2.3 CPU 同步描述符 (`struct cvi_cpu_sync_desc_t`)

```c
struct cvi_cpu_sync_desc_t {
    u32 op_type;      // 操作类型
    u32 num_bd;       // TIU 描述符数量
    u32 num_gdma;     // TDMA 描述符数量
    u32 offset_bd;    // TIU 描述符偏移
    u32 offset_gdma;  // TDMA 描述符偏移
    u32 reserved[2];  // 保留字段
    char str[(CPU_ENGINE_DESCRIPTOR_NUM - 7) * sizeof(u32)];
};
```

---

## 4. Linux 驱动接口

### 4.1 设备文件

TPU 驱动创建字符设备节点：`/dev/cvi-tpu0`

### 4.2 IOCTL 命令

| 命令 | 值 | 方向 | 描述 |
|------|-----|------|------|
| `CVITPU_SUBMIT_DMABUF` | 0x01 | W | 提交 DMA Buffer 任务 |
| `CVITPU_DMABUF_FLUSH_FD` | 0x02 | W | Flush DMA Buffer (by fd) |
| `CVITPU_DMABUF_INVLD_FD` | 0x03 | W | Invalidate DMA Buffer (by fd) |
| `CVITPU_DMABUF_FLUSH` | 0x04 | W | Flush DMA Buffer (by paddr) |
| `CVITPU_DMABUF_INVLD` | 0x05 | W | Invalidate DMA Buffer (by paddr) |
| `CVITPU_WAIT_DMABUF` | 0x06 | RW | 等待 DMA Buffer 任务完成 |
| `CVITPU_PIO_MODE` | 0x07 | W | PIO 模式配置 |
| `CVITPU_LOAD_TEE` | 0x08 | RW | 加载 TEE 安全命令 |
| `CVITPU_SUBMIT_TEE` | 0x09 | W | 提交 TEE 安全任务 |
| `CVITPU_UNLOAD_TEE` | 0x0A | W | 卸载 TEE 安全命令 |
| `CVITPU_SUBMIT_PIO` | 0x0B | W | 提交 PIO 模式任务 |
| `CVITPU_WAIT_PIO` | 0x0C | RW | 等待 PIO 任务完成 |
| `CVITPU_GET_USAGE` | 0x0D | RW | 获取 TPU 使用率 |

### 4.3 IOCTL 参数结构

#### 4.3.1 提交 DMA Buffer 任务
```c
struct cvi_submit_dma_arg {
    int fd;              // DMA Buffer 文件描述符 (ion)
    unsigned int seq_no; // 序列号
};
```

#### 4.3.2 等待任务完成
```c
struct cvi_wait_dma_arg {
    unsigned int seq_no; // 序列号
    int ret;             // 返回值
};
```

#### 4.3.3 Cache 操作
```c
struct cvi_cache_op_arg {
    unsigned long long paddr; // 物理地址
    unsigned long long size;  // 大小
    int dma_fd;               // DMA 文件描述符
};
```

#### 4.3.4 TDMA 拷贝参数 (PIO 模式)
```c
struct cvi_tdma_copy_arg {
    unsigned long long paddr_src;  // 源物理地址
    unsigned long long paddr_dst;  // 目标物理地址
    unsigned int h;                // 高度 (2D模式)
    unsigned int w_bytes;          // 宽度字节数
    unsigned int stride_bytes_src; // 源 stride
    unsigned int stride_bytes_dst; // 目标 stride
    unsigned int enable_2d;        // 是否 2D 模式
    unsigned int leng_bytes;       // 长度字节数 (1D模式)
    unsigned int seq_no;           // 序列号
};
```

---

## 5. 驱动初始化流程

### 5.1 Probe 函数流程

```
cvi_tpu_probe()
     │
     ├─► 设置 DMA 掩码 (40-bit)
     │
     ├─► 分配 cvi_tpu_device 结构
     │
     ├─► 获取资源 (platform_get_resource_byname)
     │   ├─► "tdma" - TDMA 寄存器区域
     │   └─► "tiu"  - TIU 寄存器区域
     │
     ├─► 映射寄存器 (devm_ioremap_resource)
     │   ├─► ndev->tdma_vaddr
     │   └─► ndev->tiu_vaddr
     │
     ├─► 获取 TDMA 中断 (platform_get_irq)
     │
     ├─► 注册中断处理函数 (devm_request_irq)
     │   └─► cvi_tpu_tdma_irq
     │
     ├─► 获取时钟资源 (devm_clk_get)
     │   ├─► "clk_tpu_axi"
     │   └─► "clk_tpu_fab"
     │
     ├─► 获取复位控制 (devm_reset_control_get)
     │   ├─► "res_tdma"
     │   ├─► "res_tpu"
     │   └─► "res_tpusys"
     │
     ├─► 初始化同步原语
     │   ├─► init_completion(&ndev->tdma_done)
     │   ├─► mutex_init(&ndev->dev_lock)
     │   └─► spin_lock_init(&ndev->close_lock)
     │
     ├─► 注册字符设备 (cvi_tpu_register_cdev)
     │
     ├─► 启动工作线程 (work_thread_init)
     │
     └─► 创建 proc 文件 (/proc/tpu/usage_profiling)
```

### 5.2 设备树配置示例

```dts
tpu: tpu@0x0C000000 {
    compatible = "cvitek,tpu";
    reg-names = "tdma", "tiu";
    reg = <0x00 0xc100000 0x00 0x1000>,   // TDMA registers
          <0x00 0xc101000 0x00 0x1000>;   // TIU registers
    interrupts = <GIC_SPI XX IRQ_TYPE_LEVEL_HIGH>,
                 <GIC_SPI XX IRQ_TYPE_LEVEL_HIGH>;
    interrupt-names = "tiu_irq", "tdma_irq";
    clocks = <&clk CLK_TPU_AXI>, <&clk CLK_TPU_FAB>;
    clock-names = "clk_tpu_axi", "clk_tpu_fab";
    resets = <&rst RST_TDMA>, <&rst RST_TPU>, <&rst RST_TPUSYS>;
    reset-names = "res_tdma", "res_tpu", "res_tpusys";
};
```

### 5.3 工作线程初始化

```c
static int work_thread_init(struct cvi_tpu_device *ndev)
{
    struct cvi_kernel_work *kernel_work = &ndev->kernel_work;

    // 初始化等待队列
    init_waitqueue_head(&kernel_work->task_wait_queue);
    init_waitqueue_head(&kernel_work->done_wait_queue);
    
    // 初始化任务链表
    INIT_LIST_HEAD(&kernel_work->task_list);
    spin_lock_init(&kernel_work->task_list_lock);
    INIT_LIST_HEAD(&kernel_work->done_list);
    spin_lock_init(&kernel_work->done_list_lock);

    // 创建内核线程
    kernel_work->work_thread = kthread_run(work_thread_main, ndev, 
                                           "cvitask_tpu_wor");
    return 0;
}
```

---

## 6. TPU 任务提交流程

### 6.1 任务提交路径

TPU 支持三种任务提交路径：

| 路径 | 枚举值 | 描述 |
|------|--------|------|
| `TPU_PATH_DESNORMAL` | 0 | 普通 Descriptor 模式 |
| `TPU_PATH_DESSEC` | 1 | TEE 安全 Descriptor 模式 |
| `TPU_PATH_PIOTDMA` | 2 | TDMA PIO 模式 |

### 6.2 Descriptor 模式任务提交流程

```
用户空间                           内核空间
    │                                  │
    │ ioctl(CVITPU_SUBMIT_DMABUF)      │
    ├──────────────────────────────────►
    │                                  │
    │                          cvi_tpu_submit()
    │                                  │
    │                          ┌───────▼───────┐
    │                          │ 检查任务队列   │
    │                          │ (限制100个)   │
    │                          └───────┬───────┘
    │                                  │
    │                          ┌───────▼───────┐
    │                          │ 分配 list_node │
    │                          │ 设置 pid,seq_no│
    │                          └───────┬───────┘
    │                                  │
    │                          ┌───────▼───────┐
    │                          │cvi_tpu_prepare│
    │                          │   _buffer()   │
    │                          │  获取 dma_buf │
    │                          │ 获取物理/虚拟 │
    │                          │    地址       │
    │                          └───────┬───────┘
    │                                  │
    │                          ┌───────▼───────┐
    │                          │ 加入任务队列   │
    │                          │ wake_up()唤醒 │
    │                          │   工作线程    │
    │                          └───────┬───────┘
    │                                  │
    │ ioctl(CVITPU_WAIT_DMABUF)        │
    ├──────────────────────────────────►
    │                                  │
    │                          ┌───────▼───────┐
    │                          │wait_event()   │
    │                          │ 等待完成队列  │
    │                          └───────┬───────┘
    │                                  │
    │◄─────────────────────────────────┤
    │         返回执行结果              │
```

### 6.3 工作线程处理流程

```c
static int work_thread_main(void *data)
{
    struct cvi_tpu_device *ndev = (struct cvi_tpu_device *)data;
    struct cvi_kernel_work *kernel_work = &ndev->kernel_work;

    set_freezable();
    while (!kthread_should_stop()) {
        // 等待任务
        wait_event_freezable(kernel_work->task_wait_queue,
                            !task_list_empty(kernel_work) ||
                            kthread_should_stop());

        if (!task_list_empty(kernel_work))
            work_thread_run(ndev);  // 执行任务
    }
    return 0;
}

static void work_thread_run(struct cvi_tpu_device *ndev)
{
    // 1. 从任务队列取出第一个任务
    first_node = list_first_entry(&kernel_work->task_list, ...);
    list_del(&first_node->list);

    // 2. 初始化 TPU (启用时钟、复位)
    platform_tpu_init(ndev);

    // 3. 执行 TPU 推理
    ret = cvi_tpu_run_dmabuf(ndev, first_node);
    
    // 4. 清理 Buffer
    cvi_tpu_cleanup_buffer(first_node);

    // 5. 反初始化 TPU (关闭时钟)
    platform_tpu_deinit(ndev);

    // 6. 将结果加入完成队列
    list_add_tail(&first_node->list, &kernel_work->done_list);
    wake_up_all(&kernel_work->done_wait_queue);
}
```

---

## 7. 计算执行流程

### 7.1 DMA Buffer 执行流程

```c
int platform_run_dmabuf(struct cvi_tpu_device *ndev, 
                        void *dmabuf_v, uint64_t dmabuf_p)
{
    struct dma_hdr_t *header = (struct dma_hdr_t *)dmabuf_v;
    struct cvi_cpu_sync_desc_t *desc = dmabuf_v + sizeof(struct dma_hdr_t);

    // 1. 验证 Magic Number
    if (header->dmabuf_magic_m != TPU_DMABUF_HEADER_M)
        return -1;

    // 2. 配置 ArrayBase 寄存器 (8个基地址)
    platform_run_dmabuf_setArrayBase(&cfg, header);

    // 3. 启用 PMU (可选)
    if (header->pmubuf_offset && header->pmubuf_size)
        TPUPMU_Enable(&cfg, 1, TPU_PMUEVENT_TDMABW);

    // 4. 遍历执行所有 CPU 描述符
    for (i = 0; i < header->cpu_desc_count; i++, desc++) {
        // 4.1 重新初始化完成信号
        reinit_completion(&ndev->tdma_done);
        
        // 4.2 重置命令 ID
        resync_cmd_id(&cfg);

        // 4.3 配置并启动 TIU
        if (desc->num_bd > 0)
            set_tiu_descriptor(&cfg, desc->offset_bd, desc->num_bd);

        // 4.4 配置并启动 TDMA
        if (desc->num_gdma > 0)
            set_tdma_descriptor_Fire(&cfg, desc->offset_gdma, desc->num_gdma);

        // 4.5 等待 TDMA 中断
        if (desc->num_gdma > 0) {
            ret = wait_for_completion_interruptible_timeout(
                &ndev->tdma_done, msecs_to_jiffies(TIMEOUT_MS));
        }

        // 4.6 检查完成状态
        poll_cmdbuf_done(&cfg, &id_node);
    }

    // 5. 停止 PMU
    if (u8pmu_enable)
        TPUPMU_Enable(&cfg, 0, TPU_PMUEVENT_TDMABW);

    return 0;
}
```

### 7.2 TDMA Descriptor 配置

```c
static void set_tdma_descriptor_Fire(struct TPU_PLATFORM_CFG *pCfg, 
                                     u64 desc_offset, u32 num_tdma)
{
    u8 *iomem_tdmaBase = pCfg->iomem_tdmaBase;

    // 1. 设置描述符基地址
    RAW_WRITE32(iomem_tdmaBase + TDMA_DES_BASE, desc_offset);

    // 2. 禁用调试模式
    RAW_WRITE32(iomem_tdmaBase + TDMA_DEBUG_MODE, 0x0);

    // 3. 启用 DCM (Dynamic Clock Management)
    RAW_WRITE32(iomem_tdmaBase + TDMA_DCM_DISABLE, 0x0);

    // 4. 初始化中断掩码
    RAW_WRITE32(iomem_tdmaBase + TDMA_INT_MASK, TDMA_MASK_INIT);

    // 5. 配置并启动 TDMA
    RAW_WRITE32(iomem_tdmaBase + TDMA_CTRL,
        (0x1 << TDMA_CTRL_ENABLE_BIT) |      // 使能
        (0x1 << TDMA_CTRL_MODESEL_BIT) |     // Descriptor 模式
        (num_tdma << TDMA_CTRL_DESNUM_BIT) | // 描述符数量
        (0x3 << TDMA_CTRL_BURSTLEN_BIT) |    // Burst = 16
        (0x1 << TDMA_CTRL_FORCE_1ARRAY) |    // 1 Array 模式
        (0x1 << TDMA_CTRL_INTRA_CMD_OFF) |   // 禁用 intra_cmd
        (0x1 << TDMA_CTRL_64BYTE_ALIGN_EN)); // 64字节对齐
}
```

### 7.3 TIU Descriptor 配置

```c
static void set_tiu_descriptor(struct TPU_PLATFORM_CFG *pCfg, 
                               u64 desc_offset, u32 num_bd)
{
    u8 *iomem_tiuBase = pCfg->iomem_tiuBase;
    u64 desc_addr = desc_offset << BDC_ENGINE_CMD_ALIGNED_BIT;

    // 1. 设置描述符地址 (低32位)
    RAW_WRITE32(iomem_tiuBase + BD_CTRL_BASE_ADDR + 0x4, desc_addr & 0xFFFFFFFF);
    
    // 2. 设置描述符地址 (高8位)
    regVal = RAW_READ32(iomem_tiuBase + BD_CTRL_BASE_ADDR + 0x8);
    RAW_WRITE32(iomem_tiuBase + BD_CTRL_BASE_ADDR + 0x8, 
                (regVal & 0xFFFFFF00) | (desc_addr >> 32 & 0xFF));

    // 3. 禁用预执行
    regVal = RAW_READ32(iomem_tiuBase + BD_CTRL_BASE_ADDR + 0xC);
    RAW_WRITE32(iomem_tiuBase + BD_CTRL_BASE_ADDR + 0xC, regVal | (0x1 << 11));

    // 4. 设置 1 Array, Lane = 8
    regVal = RAW_READ32(iomem_tiuBase + BD_CTRL_BASE_ADDR);
    regVal &= ~0x3FC00000;
    RAW_WRITE32(iomem_tiuBase + BD_CTRL_BASE_ADDR, regVal | (3 << 22));

    // 5. 启动 TIU
    regVal = RAW_READ32(iomem_tiuBase + BD_CTRL_BASE_ADDR);
    RAW_WRITE32(iomem_tiuBase + BD_CTRL_BASE_ADDR, regVal | 
                (0x1 << BD_DES_ADDR_VLD) |   // 描述符地址有效
                (0x1 << BD_INTR_ENABLE) |    // 中断使能
                (0x1 << BD_TPU_EN));         // TPU 使能
}
```

### 7.4 PIO 模式执行

PIO 模式通过直接写入寄存器来控制 TDMA 进行数据搬运：

```c
int platform_run_pio(struct cvi_tpu_device *ndev, 
                     struct tpu_tdma_pio_info *info)
{
    tdma_reg_t reg;
    uint32_t pio_array[16] = {0};

    reset_tdma_reg(&reg);
    reinit_completion(&ndev->tdma_done);

    // 配置 TDMA 寄存器
    reg.vld = 1;
    reg.trans_dir = 2;  // G2G 模式
    reg.src_base_addr_low = (uint32_t)(info->paddr_src);
    reg.src_base_addr_high = (info->paddr_src) >> 32;
    reg.dst_base_addr_low = (uint32_t)(info->paddr_dst);
    reg.dst_base_addr_high = (info->paddr_dst) >> 32;
    reg.eod = 1;       // End of Descriptor
    reg.intp_en = 1;   // 中断使能

    if (info->enable_2d) {
        // 2D 模式配置
        reg.trans_fmt = 0;  // Tensor 模式
        reg.src_n = 1;
        reg.src_c = 1;
        reg.src_h = info->h;
        reg.src_w = info->w_bytes;
        reg.dst_c = 1;
        reg.dst_h = reg.src_h;
        reg.dst_w = reg.src_w;
        reg.src_n_stride = info->stride_bytes_src * info->h;
        reg.src_h_stride = info->stride_bytes_src;
        reg.dst_n_stride = info->stride_bytes_dst * info->h;
        reg.dst_h_stride = info->stride_bytes_dst;
    } else {
        // 1D 模式配置
        reg.trans_fmt = 1;  // Common 模式
        reg.src_n_stride = info->leng_bytes;
    }

    // 编码寄存器值
    emit_tdma_reg(&reg, pio_array);
    
    // 启动 TDMA
    set_tdma_pio(ndev, pio_array);

    // 等待完成
    ret = wait_for_completion_interruptible_timeout(
        &ndev->tdma_done, msecs_to_jiffies(TIMEOUT_MS));

    return 0;
}
```

---

## 8. 内存管理

### 8.1 ION 内存分配

TPU 驱动使用 Linux ION (Android ION) 内存分配器来管理 DMA Buffer：

```c
static int cvi_tpu_prepare_buffer(struct cvi_list_node *node)
{
    struct ion_buffer *buffer;

    // 1. 获取 DMA Buffer
    node->dma_buf = dma_buf_get(node->dmabuf_fd);

    // 2. 开始 CPU 访问
    ret = dma_buf_begin_cpu_access(node->dma_buf, DMA_TO_DEVICE);

    // 3. 获取虚拟地址和物理地址
    buffer = node->dma_buf->priv;
    node->dmabuf_vaddr = buffer->vaddr;
    node->dmabuf_paddr = buffer->paddr;

    // 4. 验证对齐
    // pmubuf_offset 和 pmubuf_size 必须 16 字节对齐
    // dmabuf_paddr 必须 4KB 对齐

    return 0;
}
```

### 8.2 ArrayBase 寄存器

TDMA 使用 8 个 ArrayBase 寄存器来管理内存段：

| 寄存器 | 地址 | 描述 |
|--------|------|------|
| TDMA_ARRAYBASE0_L | 0x70 | Array Base 0 低32位 |
| TDMA_ARRAYBASE1_L | 0x74 | Array Base 1 低32位 |
| TDMA_ARRAYBASE2_L | 0x78 | Array Base 2 低32位 |
| TDMA_ARRAYBASE3_L | 0x7C | Array Base 3 低32位 |
| TDMA_ARRAYBASE4_L | 0x80 | Array Base 4 低32位 |
| TDMA_ARRAYBASE5_L | 0x84 | Array Base 5 低32位 |
| TDMA_ARRAYBASE6_L | 0x88 | Array Base 6 低32位 |
| TDMA_ARRAYBASE7_L | 0x8C | Array Base 7 低32位 |
| TDMA_ARRAYBASE0_H | 0x90 | Array Base 0 高8位 |
| TDMA_ARRAYBASE1_H | 0x94 | Array Base 1 高8位 |

### 8.3 Cache 操作

```c
// Cache Flush (CPU → Device)
static int cvi_tpu_cache_flush(struct cvi_tpu_device *ndev, unsigned long arg)
{
    struct cvi_cache_op_arg flush_arg;
    copy_from_user(&flush_arg, ...);
    
#if defined(__riscv)
    arch_sync_dma_for_device(flush_arg.paddr, flush_arg.size, DMA_TO_DEVICE);
#else
    __dma_map_area(phys_to_virt(flush_arg.paddr), flush_arg.size, DMA_TO_DEVICE);
#endif
    smp_mb();  // 内存屏障
    return 0;
}

// Cache Invalidate (Device → CPU)
static int cvi_tpu_cache_invalidate(struct cvi_tpu_device *ndev, unsigned long arg)
{
    struct cvi_cache_op_arg invalidate_arg;
    copy_from_user(&invalidate_arg, ...);
    
#if defined(__riscv)
    arch_sync_dma_for_device(invalidate_arg.paddr, invalidate_arg.size, DMA_FROM_DEVICE);
#else
    __dma_map_area(phys_to_virt(invalidate_arg.paddr), invalidate_arg.size, DMA_FROM_DEVICE);
#endif
    smp_mb();
    return 0;
}
```

---

## 9. 中断处理机制

### 9.1 TDMA 中断处理

```c
static irqreturn_t cvi_tpu_tdma_irq(int irq, void *data)
{
    struct cvi_tpu_device *ndev = data;

    spin_lock(&ndev->close_lock);
    if (ndev->use_count == 0) {
        spin_unlock(&ndev->close_lock);
        return IRQ_HANDLED;
    }

    ret = platform_tdma_irq(ndev);
    spin_unlock(&ndev->close_lock);
    return ret;
}

irqreturn_t platform_tdma_irq(struct cvi_tpu_device *ndev)
{
    // 清除中断并完成信号
    platform_clear_int(ndev);
    complete(&ndev->tdma_done);
    return IRQ_HANDLED;
}
```

### 9.2 中断状态清除

```c
void platform_clear_int(struct cvi_tpu_device *ndev)
{
    u32 reg_value, int_status;

    // 读取中断状态
    reg_value = RAW_READ32(ndev->tdma_vaddr + TDMA_INT_MASK);
    int_status = (reg_value >> 16) & ~(TDMA_MASK_INIT);

    // 检查中断类型
    // TDMA_INT_EOD (0x1) - End of Descriptor
    // TDMA_INT_EOPMU (0x8000) - End of PMU
    if (int_status != TDMA_INT_EOD && int_status != TDMA_INT_EOPMU) {
        pr_err("TDMA error interrupt: 0x%x\n", reg_value);
    }

    // 清除中断
    RAW_WRITE32(ndev->tdma_vaddr + TDMA_INT_MASK, 0xFFFF0000);
    
    // 备份寄存器状态 (用于 suspend/resume)
    tpu_reg_backup.tdma_int_mask = RAW_READ32(ndev->tdma_vaddr + TDMA_INT_MASK);
    tpu_reg_backup.tdma_sync_status = RAW_READ32(ndev->tdma_vaddr + TDMA_SYNC_STATUS);
}
```

### 9.3 中断掩码位定义

| 位 | 名称 | 描述 |
|----|------|------|
| 0 | EOD | End of Descriptor |
| 15 | EOPMU | End of PMU |
| 5 | NCHW_ERR | NCHW/Stride=0 错误 (被忽略) |

---

## 10. 电源管理

### 10.1 TPU 初始化/反初始化

```c
int platform_tpu_init(struct cvi_tpu_device *ndev)
{
    // 1. 启用时钟
    if (ndev->clk_tpu_axi && ndev->clk_tpu_fab) {
        clk_prepare_enable(ndev->clk_tpu_axi);
        clk_prepare_enable(ndev->clk_tpu_fab);
    }

    // 2. 复位 TPU
    platform_tpu_reset(ndev);
    return 0;
}

void platform_tpu_deinit(struct cvi_tpu_device *ndev)
{
    // 禁用时钟
    if (ndev->clk_tpu_axi && ndev->clk_tpu_fab) {
        clk_disable_unprepare(ndev->clk_tpu_axi);
        clk_disable_unprepare(ndev->clk_tpu_fab);
    }
}
```

### 10.2 TPU 复位

```c
int platform_tpu_reset(struct cvi_tpu_device *ndev)
{
    if (ndev->rst_tdma && ndev->rst_tpu && ndev->rst_tpusys) {
        // Assert 复位
        reset_control_assert(ndev->rst_tdma);
        reset_control_assert(ndev->rst_tpu);
        reset_control_assert(ndev->rst_tpusys);

        // Deassert 复位
        reset_control_deassert(ndev->rst_tdma);
        reset_control_deassert(ndev->rst_tpu);
        reset_control_deassert(ndev->rst_tpusys);
    }
    return 0;
}
```

### 10.3 Suspend/Resume

```c
static int cvi_tpu_suspend(struct device *dev)
{
    if (tpu_suspend.running_cnt) {
        // 备份寄存器
        platform_tpu_suspend(ndev);
    }
    return 0;
}

static int cvi_tpu_resume(struct device *dev)
{
    if (tpu_suspend.running_cnt) {
        // 恢复寄存器
        platform_tpu_resume(ndev);
    }
    return 0;
}

int platform_tpu_suspend(struct cvi_tpu_device *ndev)
{
    // 备份所有关键寄存器
    tpu_reg_backup.tdma_int_mask = RAW_READ32(...);
    tpu_reg_backup.tdma_sync_status = RAW_READ32(...);
    tpu_reg_backup.tdma_arraybase0_l = RAW_READ32(...);
    // ... 备份其他寄存器 ...

    // 如果 TDMA 正在运行，等待完成
    if (tpu_reg_backup.tdma_ctrl & (0x1 << TDMA_CTRL_ENABLE_BIT)) {
        // 轮询等待中断
        // ...
    }

    // 禁用时钟
    clk_disable_unprepare(ndev->clk_tpu_axi);
    clk_disable_unprepare(ndev->clk_tpu_fab);
    return 0;
}

int platform_tpu_resume(struct cvi_tpu_device *ndev)
{
    // 启用时钟
    clk_prepare_enable(ndev->clk_tpu_axi);
    clk_prepare_enable(ndev->clk_tpu_fab);

    // 恢复所有寄存器
    RAW_WRITE32(... + TDMA_INT_MASK, tpu_reg_backup.tdma_int_mask);
    RAW_WRITE32(... + TDMA_ARRAYBASE0_L, tpu_reg_backup.tdma_arraybase0_l);
    // ... 恢复其他寄存器 ...
    return 0;
}
```

---

## 11. 性能监控 (PMU)

### 11.1 PMU 事件类型

| 事件 | 值 | 描述 |
|------|-----|------|
| `TPU_PMUEVENT_BANKCONFLICT` | 0x0 | Bank 冲突计数 |
| `TPU_PMUEVENT_STALLCNT` | 0x1 | Stall 周期计数 |
| `TPU_PMUEVENT_TDMABW` | 0x2 | TDMA 带宽统计 |
| `TPU_PMUEVENT_TDMAWSTRB` | 0x3 | TDMA 写 Strobe |

### 11.2 PMU 类型

| 类型 | 值 | 描述 |
|------|-----|------|
| `TPU_PMUTYPE_TDMALOAD` | 1 | TDMA 加载操作 |
| `TPU_PMUTYPE_TDMASTORE` | 2 | TDMA 存储操作 |
| `TPU_PMUTYPE_TDMAMOVE` | 3 | TDMA 移动操作 |
| `TPU_PMUTYPE_TIU` | 4 | TIU 操作 |

### 11.3 PMU 数据结构

```c
struct TPU_PMU_DOUBLEEVENT {
    u64 type:4;         // PMU 类型
    u64 desID:16;       // 描述符 ID
    u64 eventCnt0:22;   // 事件计数 0
    u64 eventCnt1:22;   // 事件计数 1
    u32 endTime;        // 结束时间
    u32 startTime;      // 开始时间
};
```

### 11.4 PMU 使能/禁用

```c
int TPUPMU_Enable(struct TPU_PLATFORM_CFG *pCfg, u8 enable, 
                  enum TPU_PMUEVENT event)
{
    struct TPU_PMUCONFIG config;

    if (enable) {
        u64 bufAddr = pCfg->pmubuf_addr_p >> 4;  // 地址右移 4 位
        u64 bufSize = pCfg->pmubuf_size >> 4;    // 大小右移 4 位

        config.enable = 1;
        config.event = event;
        config.enable_tdma = 1;
        config.enable_tpu = 1;
        config.bufBaseAddr = bufAddr;
        config.bufSize = bufSize;
    } else {
        config.enable = 0;
    }

    TPUPMU_Config(pCfg, &config);
    return 0;
}
```

### 11.5 PMU 寄存器

| 寄存器 | 偏移 | 描述 |
|--------|------|------|
| TPUPMU_CTRL | 0x200 | PMU 控制寄存器 |
| TPUPMU_BUFBASE | 0x20C | PMU Buffer 基地址 |
| TPUPMU_BUFSIZE | 0x210 | PMU Buffer 大小 |

### 11.6 使用率监控 (Profiling)

驱动支持通过 `/proc/tpu/usage_profiling` 进行 TPU 使用率监控：

```bash
# 启用 profiling
echo 1 > /proc/tpu/usage_profiling

# 查看使用率
cat /proc/tpu/usage_profiling

# 启用循环打印模式
echo 2 > /proc/tpu/usage_profiling

# 禁用 profiling
echo 0 > /proc/tpu/usage_profiling
```

---

## 12. 寄存器定义

### 12.1 TDMA 寄存器映射

| 寄存器 | 偏移 | 描述 |
|--------|------|------|
| TDMA_CTRL | 0x00 | TDMA 控制寄存器 |
| TDMA_DES_BASE | 0x04 | 描述符基地址 |
| TDMA_INT_MASK | 0x08 | 中断掩码/状态 |
| TDMA_SYNC_STATUS | 0x0C | 同步状态 |
| TDMA_CMD_ACCP0-15 | 0x10-0x4C | PIO 命令寄存器 |
| TDMA_ARRAYBASE0-7_L | 0x70-0x8C | Array 基地址低32位 |
| TDMA_ARRAYBASE0-1_H | 0x90-0x94 | Array 基地址高8位 |
| TDMA_DEBUG_MODE | 0xA0 | 调试模式 |
| TDMA_DCM_DISABLE | 0xA4 | DCM 禁用 |
| TDMA_STATUS | 0xEC | TDMA 状态 |

### 12.2 TDMA_CTRL 位定义

| 位 | 名称 | 描述 |
|----|------|------|
| 0 | ENABLE | TDMA 使能 |
| 1 | MODESEL | 0=PIO, 1=Descriptor |
| 2 | RESET_SYNCID | 复位同步 ID |
| 5 | FORCE_1ARRAY | 强制 1 Array 模式 |
| 6 | FORCE_2ARRAY | 强制 2 Array 模式 |
| 8-9 | BURSTLEN | Burst 长度 (0=1,1=4,2=8,3=16) |
| 10 | 64BYTE_ALIGN_EN | 64字节对齐使能 |
| 13 | INTRA_CMD_OFF | 禁用 intra_cmd |
| 16-31 | DESNUM | 描述符数量 |

### 12.3 TIU 寄存器映射

| 寄存器 | 偏移 | 描述 |
|--------|------|------|
| BD_CMD_BASE_ADDR | 0x00 | 命令基地址 |
| BD_CTRL_BASE_ADDR | 0x100 | 控制基地址 |

### 12.4 BD_CTRL 位定义

| 位 | 名称 | 描述 |
|----|------|------|
| 0 | TPU_EN | TPU 使能 |
| 22-29 | LANE_NUM | Lane 数量 |
| 30 | DES_ADDR_VLD | 描述符地址有效 |
| 31 | INTR_ENABLE | 中断使能 |

### 12.5 TDMA 描述符结构

```c
typedef struct {
    uint32_t vld;               // 有效位
    uint32_t compress_en;       // 压缩使能
    uint32_t eod;               // End of Descriptor
    uint32_t intp_en;           // 中断使能
    uint32_t bar_en;            // Barrier 使能
    uint32_t trans_dir;         // 传输方向 (0:TG2L,1:L2TG,2:G2G,3:L2L)
    uint32_t trans_fmt;         // 传输格式 (0:tensor,1:common)
    uint32_t cmd_id;            // 命令 ID
    uint32_t dst_fmt;           // 目标格式
    uint32_t src_fmt;           // 源格式
    uint32_t wait_id_tpu;       // 等待 TIU ID
    uint32_t wait_id_other_tdma;// 等待其他 TDMA ID
    uint32_t src_base_reg_sel;  // 源基地址寄存器选择
    uint32_t dst_base_reg_sel;  // 目标基地址寄存器选择
    uint32_t dst_h_stride;      // 目标 H stride
    uint32_t dst_c_stride_low;  // 目标 C stride 低16位
    uint32_t dst_n_stride;      // 目标 N stride
    uint32_t src_h_stride;      // 源 H stride
    uint32_t src_c_stride_low;  // 源 C stride 低16位
    uint32_t src_n_stride;      // 源 N stride
    uint32_t dst_c, src_c;      // 目标/源 C 维度
    uint32_t dst_w, dst_h;      // 目标 W/H 维度
    uint32_t src_w, src_h;      // 源 W/H 维度
    uint32_t dst_base_addr_low; // 目标地址低32位
    uint32_t src_base_addr_low; // 源地址低32位
    uint32_t src_n;             // 源 N 维度
    uint32_t dst_base_addr_high;// 目标地址高8位
    uint32_t src_base_addr_high;// 源地址高8位
    // ... 其他字段
} tdma_reg_t;
```

---

## 13. 用户空间接口

### 13.1 基本使用示例

```c
#include <stdio.h>
#include <fcntl.h>
#include <sys/ioctl.h>
#include <unistd.h>

// IOCTL 定义
#define IOCTL_TPU_BASE 'p'
#define CVITPU_SUBMIT_DMABUF  _IOW(IOCTL_TPU_BASE, 0x01, unsigned long long)
#define CVITPU_WAIT_DMABUF    _IOWR(IOCTL_TPU_BASE, 0x06, unsigned long long)
#define CVITPU_GET_USAGE      _IOWR(IOCTL_TPU_BASE, 0x0D, unsigned long long)

struct cvi_submit_dma_arg {
    int fd;
    unsigned int seq_no;
};

struct cvi_wait_dma_arg {
    unsigned int seq_no;
    int ret;
};

int main()
{
    int tpu_fd = open("/dev/cvi-tpu0", O_RDWR);
    if (tpu_fd < 0) {
        perror("open tpu device failed");
        return -1;
    }

    // 准备 DMA Buffer (通过 ION 分配)
    int ion_fd = /* 通过 ION 分配的 fd */;
    
    // 提交任务
    struct cvi_submit_dma_arg submit_arg = {
        .fd = ion_fd,
        .seq_no = 1
    };
    ioctl(tpu_fd, CVITPU_SUBMIT_DMABUF, &submit_arg);

    // 等待完成
    struct cvi_wait_dma_arg wait_arg = {
        .seq_no = 1
    };
    ioctl(tpu_fd, CVITPU_WAIT_DMABUF, &wait_arg);
    
    printf("TPU result: %d\n", wait_arg.ret);

    close(tpu_fd);
    return 0;
}
```

### 13.2 获取 TPU 使用率

```c
int getIpuUtilization(float *utilization, int time_interval)
{
    int fd = open("/dev/cvi-tpu0", O_RDWR);
    uint64_t start_time_us, end_time_us;
    
    // 获取开始时间
    ioctl(fd, CVITPU_GET_USAGE, &start_time_us);
    
    sleep(time_interval);
    
    // 获取结束时间
    ioctl(fd, CVITPU_GET_USAGE, &end_time_us);
    
    // 计算使用率
    *utilization = ((float)(end_time_us - start_time_us) / 
                   (1000000.0f * time_interval)) * 100.0f;
    
    close(fd);
    return 0;
}
```

### 13.3 TDMA PIO 模式示例

```c
struct cvi_tdma_copy_arg {
    unsigned long long paddr_src;
    unsigned long long paddr_dst;
    unsigned int h;
    unsigned int w_bytes;
    unsigned int stride_bytes_src;
    unsigned int stride_bytes_dst;
    unsigned int enable_2d;
    unsigned int leng_bytes;
    unsigned int seq_no;
};

struct cvi_tdma_wait_arg {
    unsigned int seq_no;
    int ret;
};

// 1D 拷贝
int tdma_copy_1d(int fd, uint64_t src, uint64_t dst, uint32_t length)
{
    struct cvi_tdma_copy_arg copy_arg = {
        .paddr_src = src,
        .paddr_dst = dst,
        .enable_2d = 0,
        .leng_bytes = length,
        .seq_no = 1
    };
    ioctl(fd, CVITPU_SUBMIT_PIO, &copy_arg);
    
    struct cvi_tdma_wait_arg wait_arg = { .seq_no = 1 };
    ioctl(fd, CVITPU_WAIT_PIO, &wait_arg);
    
    return wait_arg.ret;
}

// 2D 拷贝
int tdma_copy_2d(int fd, uint64_t src, uint64_t dst,
                 uint32_t h, uint32_t w,
                 uint32_t src_stride, uint32_t dst_stride)
{
    struct cvi_tdma_copy_arg copy_arg = {
        .paddr_src = src,
        .paddr_dst = dst,
        .h = h,
        .w_bytes = w,
        .stride_bytes_src = src_stride,
        .stride_bytes_dst = dst_stride,
        .enable_2d = 1,
        .seq_no = 1
    };
    ioctl(fd, CVITPU_SUBMIT_PIO, &copy_arg);
    
    struct cvi_tdma_wait_arg wait_arg = { .seq_no = 1 };
    ioctl(fd, CVITPU_WAIT_PIO, &wait_arg);
    
    return wait_arg.ret;
}
```

---

## 14. 开发指南

### 14.1 驱动编译

```bash
# 进入驱动目录
cd /home/os/riscv/sg2002/osdrv/interdrv/tpu

# 编译驱动
make ARCH=riscv \
     CVIARCH=CV181X \
     CVIARCH_L=cv181x \
     CHIP_CODE=mars \
     CROSS_COMPILE=riscv64-unknown-linux-musl- \
     -C <kernel_build_dir> \
     M=$(pwd) modules

# 生成 cv181x_tpu.ko
```

### 14.2 加载驱动

```bash
# 加载驱动
insmod /lib/modules/cv181x_tpu.ko

# 创建设备节点 (如果没有 udev)
major=$(cat /proc/devices | awk '$2=="cvi-tpu" {print $1}')
mknod /dev/cvi-tpu0 c $major 0
chmod 664 /dev/cvi-tpu0
```

### 14.3 DMA Buffer 准备

TPU 需要的 DMA Buffer 结构：

```
┌────────────────────────────────────────────────┐
│              dma_hdr_t (128 bytes)             │
│  - magic, size, desc_count                     │
│  - arraybase_0-7                               │
│  - pmubuf_offset, pmubuf_size                  │
├────────────────────────────────────────────────┤
│         CPU Sync Descriptors (N * 56 bytes)    │
│  - num_bd, num_gdma                            │
│  - offset_bd, offset_gdma                      │
├────────────────────────────────────────────────┤
│              TIU Descriptors                   │
│         (aligned to 256 bytes)                 │
├────────────────────────────────────────────────┤
│             TDMA Descriptors                   │
│          (64 bytes each)                       │
├────────────────────────────────────────────────┤
│              Weight Data                       │
├────────────────────────────────────────────────┤
│              Neuron Data                       │
├────────────────────────────────────────────────┤
│              PMU Buffer (optional)             │
│          (16 bytes aligned)                    │
└────────────────────────────────────────────────┘
```

### 14.4 调试技巧

1. **使用 proc 文件系统**:
   ```bash
   # 查看 TPU 使用率
   cat /proc/tpu/usage_profiling
   ```

2. **使用 dmesg 查看日志**:
   ```bash
   dmesg | grep -i tpu
   dmesg | grep -i tdma
   ```

3. **启用调试输出** (编译时):
   ```c
   // 在 Makefile 中添加
   ccflags-y += -DDEBUG
   ```

4. **检查寄存器状态**:
   ```bash
   # 使用 devmem2 读取 TDMA 状态
   devmem2 0x0C0000EC  # TDMA_STATUS
   ```

### 14.5 常见问题

| 问题 | 可能原因 | 解决方案 |
|------|----------|----------|
| 超时错误 | 时钟未启用 | 检查 clk_prepare_enable |
| 地址对齐错误 | Buffer 未对齐 | pmubuf 16字节对齐，dmabuf 4KB对齐 |
| 中断未响应 | 中断配置错误 | 检查设备树中断配置 |
| 任务队列满 | 任务积压 | 增加等待时间或减少提交频率 |

### 14.6 性能优化建议

1. **批量提交**: 合并多个小任务为一个大的 DMA Buffer
2. **流水线**: 使用多个 seq_no 实现任务流水线
3. **内存对齐**: 确保数据 64 字节对齐以获得最佳 DMA 性能
4. **PMU 分析**: 使用 PMU 分析瓶颈
5. **时钟管理**: 避免频繁的时钟开关

---

## 附录 A: 参考资源

- Sophgo 官方文档: https://doc.sophgo.com/
- GitHub 仓库: https://github.com/sophgo
- TPU-KERNEL 开发指南: https://doc.sophgo.com/sdk-docs/v23.05.01/docs_latest_release/docs/tpu_kernel/

## 附录 B: 版本历史

| 版本 | 日期 | 描述 |
|------|------|------|
| 1.0 | 2026-01-28 | 初始版本 |

---

*本文档基于 SG2002 TPU 驱动源码的分析，供开发参考。*
