# CHANGELOG

## v1.0.0 — 2026-12-26（接口冻结）

- **快照提交**：`d09e8e2`（合并 `af05374` + `566c684`，tree `0874abe`）
- **依据**：ADR-0001 **v1.6.2**、`SDK需求与接口契约_v1.0.md`
- **正式留档**（profile v3，L6 默认，41,000 行窗口）：

  | 指标 | 数值 |
  | --- | --- |
  | 体积 | 1,920,492 B = **60.60%**（同数据 JSON `gzip -9` 基线 3,169,172 B） |
  | 首屏 P50 / P95 | **361 / 384 ms**（A 档 100 Mbps / 30 ms） |
  | 滚动 FPS | **57.83–59.84**（longtask 0） |
  | 补帧间隔 P95 | **38.53 ms** |
  | 单帧编码 P95（L6） | **7.61 ms** |

- **错误目录**：对外 **30** 个码；ERROR 帧仅承载 `SCS-SRV-001`（DATASET_READ_ERROR）、
  `SCS-SRV-002`（SERVER_SHUTDOWN）、`SCS-SRV-003`（INTERNAL_ERROR），其余全部客户端本地检出。
- **默认配置**：全 L6（`SPEEDTEAM_ZSTD_STEADY_LEVEL=6`，分级默认关闭）、并发 8、阻塞池 2、reactor 2 线程。
- **冻结范围**：wire 格式与公共接口（帧头 36 B、前缀 12 B、错误码语义、SDK/TS 公共 API）自此冻结，
  改动需**升版本 + 架构师评审**。详见 [sdk/BENCH-PROFILE-V3.md](sdk/BENCH-PROFILE-V3.md)、
  [sdk/ERROR-COVERAGE.md](sdk/ERROR-COVERAGE.md)。

### 仓库起点说明

**`d09e8e2` 之前的提交历史已被平台 squash，本仓库从该快照起。**
后续改动请基于 `d09e8e2`/`v1.0.0` 演进，不要以更早的提交号作为基线引用。
