# Shadowmoon Desk

> 桌面分区，自动归位

在原生桌面上加一层格子，**每个格子背后是一个真实文件夹**。
文件拖进格子就是存进那个文件夹，删掉 Desk 文件一根毫毛都不会少。

属于 **Shadowmoon** 桌面应用家族。每个应用都能单独使用，接入协作总线后可与其它应用联动 ——
散是满天星，聚是一个整体。

## 它是什么，不是什么

| 是 | 不是 |
|---|---|
| 桌面上的收纳层 | 资源管理器的替代品 |
| 真实文件夹的视图 | 私有文件库 |
| 常驻的一层界面 | 一次性整理工具 |

> 参考 [DeskBox](https://github.com/Tianyu199509/DeskBox) 的思路（格子层），但走自己的路：
> DeskBox 在一个应用里装很多功能，Desk 只提供「格子」这个壳，数据由家族里的应用供。

## v0.1 功能

- 一个格子映射一个真实文件夹（默认桌面，可随时更换）
- 读一层目录，目录排在文件前面
- 系统真实图标（Shell 提取，按扩展名缓存）
- 单击选中、双击打开
- 记住位置与尺寸，下次启动回到原位
- 跳过隐藏文件与 `desktop.ini`

## 开发中（按顺序）

| 版本 | 内容 |
|---|---|
| v0.2 | 多格子、拖文件进来 |
| v0.3 | 胶囊模式（收起/悬停展开） |
| v0.4 | 格子组（标签页） |
| v0.5 | 功能格子：待办接 Todo、音乐接 SMTC |
| v0.6 | 桌面整理工作台 |

## 技术栈

- **外壳**：Tauri 2（Windows 原生窗口 + WebView2）
- **前端**：React 19 + TypeScript + Vite
- **后端**：Rust
- **图标**：`SHGetFileInfoW` → `DrawIconEx` → DIB → PNG

## 开发

```bash
npm install

npm run dev        # 前端开发服务器，默认 http://localhost:1434
npm run tauri dev  # 启动桌面外壳
```

后端测试：

```bash
cd src-tauri
cargo test
```

## 设计约束

格子的所有颜色、圆角、动效都取自 `packages/tokens/tokens.css`：

- 容器 **6px 圆角**（不做大圆角，那是胶囊形态的特权）
- 1px 线条分层，不堆阴影
- 金色只做焦点标识，不做铺面、不做发光
- 缓动统一 `cubic-bezier(0.2, 0, 0, 1)`，禁止 bounce
- 不用 Mica / Acrylic / DWM 系统圆角 / 系统强调色

## 打包

```bash
npm run tauri build
```

## 许可

[MIT](LICENSE)
