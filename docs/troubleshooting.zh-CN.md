# 故障排查：X11 + 软件渲染下窗口空白/透明

## 现象

在部分 Linux 机器或虚拟机（尤其是没有可用硬件 Vulkan、X11 会话、使用 Mesa 软件渲染 `llvmpipe` 的环境）中启动 TuxLens 后：

- 窗口能正常创建、标题栏正常显示、进程不崩溃，日志甚至没有报错；
- 窗口内容区完全空白或透明，能直接看到后面的其他窗口；
- 启动日志类似：

```
Found 2 GPU adapter(s):
  - llvmpipe (LLVM ...) (backend=Vulkan, type=Cpu)
  - llvmpipe (LLVM ...) (backend=Gl, type=Cpu)
Selected GPU adapter: "llvmpipe ..." (Vulkan)
```

本仓库当前使用的 `gpui 0.3.0` 在 Linux/X11 下会优先选择 Vulkan 适配器。即使 Vulkan 只是 Mesa 的软件实现 `llvmpipe`（lavapipe），GPUI 也会选择它，而不是 OpenGL 软件实现。

## 原因

这是 GPUI 与 Mesa 软件 Vulkan 在 X11 上的已知兼容问题（上游 issue：<https://github.com/zed-industries/gpui/issues/192>）：

1. GPUI 在 X11 上默认创建 32 位 ARGB visual 的窗口。
2. 在 X 服务器没有 DRI3 / 共享内存 pixmap 时，旧版 Mesa 软件 Vulkan（lavapipe）通过核心协议 `PutImage` 提交帧，并且把深度写死为 24。
3. X 服务器拒绝向 32 位窗口写入 24 位图像（`BadMatch`），所有帧都被丢弃。
4. 创建 surface、配置和 present 调用都返回“成功”，GPUI 又没有把 X Error 暴露出来，因此表现为：进程正常、日志正常、窗口存在，但永远不显示内容。

上游在 Mesa 24.0.2 和 GPUI 后续 PR 中修复了该问题：

- Mesa 修复：使用 swapchain 的真实 depth 提交帧（Mesa MR 27605）
- GPUI 修复 PR：#1233（软件 Vulkan 无法向 X11 窗口绘帧时优先选择 OpenGL）、#848（无合成器时使用不透明 visual）
- 相关 issue：#192、#187、#52062

本仓库依赖的 `gpui 0.3.0` 早于这些修复，因此需要手动规避。

## 规避方法

强制让 GPUI 使用**软件 OpenGL（llvmpipe GL）**，不要使用软件 Vulkan：

```bash
VK_ICD_FILENAMES=/nonexistent.json \
VK_DRIVER_FILES=/nonexistent.json \
LIBGL_ALWAYS_SOFTWARE=1 \
cargo run
```

或对已构建的二进制：

```bash
VK_ICD_FILENAMES=/nonexistent.json \
VK_DRIVER_FILES=/nonexistent.json \
LIBGL_ALWAYS_SOFTWARE=1 \
./target/debug/tuxlens
```

各变量作用：

| 环境变量 | 作用 |
| --- | --- |
| `VK_ICD_FILENAMES=/nonexistent.json` | 让 Vulkan loader 找不到 ICD，屏蔽软件 Vulkan 适配器 |
| `VK_DRIVER_FILES=/nonexistent.json` | 新版 Vulkan loader 使用的等价变量，兼容不同版本的 loader |
| `LIBGL_ALWAYS_SOFTWARE=1` | 强制 OpenGL 使用 llvmpipe。避免落到只有 OpenGL 2.1 的老旧硬件驱动（如部分 loonggpu 驱动）上，wgpu 的 GL 后端需要更新的 OpenGL/GLES 能力 |

启动成功的日志应包含：

```
Found 1 GPU adapter(s):
  - llvmpipe (LLVM ...) (backend=Gl, type=Cpu)
Selected GPU adapter: "llvmpipe ..." (Gl)
```

## 说明与限制

- 这是纯 CPU 软件渲染，界面可用但会占用更多 CPU，性能不如硬件加速。
- 该问题只影响特定组合（X11 + 软件 Vulkan + 无 DRI3/共享内存）；有可用硬件 GPU 加速、或使用 Wayland 且图形栈正常的虚拟机/物理机通常不受影响。
- 如果系统上根本没有可用 OpenGL（例如缺少 `libEGL`/Mesa OpenGL 驱动），这条规避方式也无法工作，需要补齐软件 OpenGL 运行库或升级图形驱动。
- 后续升级到包含上游修复的 GPUI 版本（PR #1233、#848 之后）后，可以去掉这些环境变量。

## 参考

- GPUI issue #192: Linux/X11: llvmpipe Vulkan window is transparent, GL renders on the same system
  <https://github.com/zed-industries/gpui/issues/192>
- GPUI PR #1233: gpui_renderer_wgpu: Prefer OpenGL over software Vulkan that cannot draw into X11 windows
  <https://github.com/zed-industries/gpui/pull/1233>
- GPUI PR #848: gpui_platform_linux: Use an opaque X11 visual when no compositing manager runs
  <https://github.com/zed-industries/gpui/pull/848>
- Zed issue #52062: Wayland + llvmpipe + Mesa 26.0 透明问题
  <https://github.com/zed-industries/zed/issues/52062>
