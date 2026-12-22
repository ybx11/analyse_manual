# 手搓别名分析项目规划（Rust 入门版）

> 目标：从零开始，用 Rust 实现一个针对 rustc MIR 的小型 points-to 别名分析器。
> 方式：按“垂直小切片”分阶段推进，每个阶段都能编译、运行、测试，并有可见的阶段性成果。

## 总体原则

- 先做**单函数、过程内、能正确处理赋值/引用/解引用的 points-to**，再逐步加 CFG、聚合类型、函数调用。
- 每个阶段结束必须满足：
  1. `cargo check` 通过；
  2. `cargo test` 通过；
  3. 能用环境变量跑一个小 testcase，看到预期输出。
- 每阶段一个 git commit，写清楚本阶段做了什么；卡住就回退到上一个可用阶段。
- 现有实现只作为参考，不直接照抄；rustc API 不确定时查 sysroot 源码：
  `$(rustc --print sysroot)/lib/rustlib/rustc-src/rust/compiler/`。
- 前期不追求边角场景（union、coroutine、复杂泛型、跨函数分析、精度优化），优先跑通主干。
- 所有工具链相关代码用固定的 nightly（`rust-toolchain.toml`），不要随便升级，避免 `rustc_private` API 变化。

## 新项目建议结构

```
alias-from-scratch/
├── Cargo.toml
├── build.rs                 # 链接 sysroot 里的 libLLVM 等（可从旧项目拷）
├── rust-toolchain.toml      # 固定 nightly
├── ROADMAP.md
├── testcases/               # 手写的小 Rust 函数，用于观察 MIR 和分析结果
│   ├── 00_hello.rs
│   ├── 01_branch.rs
│   └── ...
└── src/
    ├── main.rs              # rustc 驱动入口、MIR 打印、按函数过滤
    ├── place.rs             # APlace / Proj / normalize
    ├── state.rs             # AliasState / Storage / join / may_alias
    └── analysis.rs          # 语句/终止符处理、CFG 数据流、结果输出
```

---

## 阶段 0：环境和 MIR 小工具（约 1 天）

### 目标

搞清楚“一个 Rust 函数在编译器里长什么样”，并搭好最小可运行骨架。

### 任务

- [ ] 创建 Cargo 项目，配置 `rust-toolchain.toml`（固定 nightly，含 `rustc-dev`、`rust-src`）。
- [ ] 写最小 `main.rs`：
  - `#![feature(rustc_private)]`，声明需要的 `extern crate`；
  - 实现 `Callbacks::after_analysis`，读取环境变量 `MIR_ALIAS_FN` 作为函数名过滤；
  - 遍历 `tcx.mir_keys(())`，调用 `tcx.optimized_mir(def_id)`；
  - 用 `rustc_middle::mir::pretty::MirWriter` 打印 MIR。
- [ ] 写 `testcases/00_hello.rs`：包含局部变量和简单引用的函数。
- [ ] 对着 MIR 逐行理解：`_0`、`_1`、`bb0`、`StorageLive`/`StorageDead`、`_3 = &_1`、`goto` 等。

### 验收

```bash
MIR_ALIAS_FN=foo cargo run -- --crate-type lib --edition 2021 testcases/00_hello.rs
```

能够打印出目标函数的完整 MIR。

### 学到的 Rust

Cargo、模块、`Option`/`Result`、迭代器基础、`writeln!`、trait 实现。

---

## 阶段 1：`APlace` 与 `normalize`（约 2 天）

### 目标

把 MIR 的 `Place` 转换成自己定义的、简单可比较的 place 表示。

### 任务

- [ ] `place.rs` 定义：
  ```rust
  enum Proj { Field(u32), Index, Downcast(u32), Deref }
  struct APlace { local: u32, proj: Vec<Proj> }
  ```
- [ ] 实现 `APlace::root`、`push`、`is_prefix_of`，为后续强/弱更新和别名判断做准备。
- [ ] 实现 `normalize(body, place)`：
  - 遍历 `place.projection`；
  - 把 `PlaceElem::Field`、`Index`/`ConstantIndex`/`Subslice`、`Deref`、`Downcast` 映射到 `Proj`；
  - union 字段投影先简化处理（折叠到基址）。
- [ ] 实现 `Display` 方便调试。
- [ ] 用 `Visitor` 或直接遍历语句，输出每个 place 的归一化结果（例如 `MIR_ALIAS_PLACES=1`）。

### 验收

- [ ] 单元测试：`(*_2).0` 的 normalize / Display / prefix 关系正确。
- [ ] `MIR_ALIAS_PLACES=1` 跑 `01_branch.rs`，能看出 `_4 = &_2`、`&(*_6)` 归一化的结果。

### 学到的 Rust

enum、`match`、`derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)`、`Display`、`Vec`、`&[T]`。

---

## 阶段 2：最小 points-to 状态与赋值（约 2-3 天）

### 目标

只处理**直线代码**（不分支、不调用），能回答“`p` 指向谁”。

### 任务

- [ ] `state.rs` 定义 `AliasState`：先用 `BTreeMap<APlace, BTreeSet<APlace>>`（暂不做 `Unknown`）。
- [ ] 实现：
  - `read(place)`：读 place 中保存的指针值集合；
  - `write_strong(place, value)`：单目标强更新（先实现覆盖语义）；
  - `eval_rvalue` 只处理 `Rvalue::Use`、`Rvalue::Ref`（`&place` 的结果是 `place` 的地址集合）；
  - `apply_statement` 只处理 `StatementKind::Assign`。
- [ ] 写直线代码测试：
  ```rust
  fn demo(x: i32, y: i32) {
      let p = &x;
      let q = p;
      let _ = *q;
  }
  ```
  观察 `_p -> {_x}`、`_q -> {_x}` 之类的结果。

### 验收

- [ ] 单元测试覆盖 `&x`、指针 copy 后指向关系保持。
- [ ] 直接构造 `AliasState` 的 `#[cfg(test)]` 断言测试。

### 学到的 Rust

所有权与借用、`BTreeMap`/`BTreeSet`、`Option`、方法 `&mut self`、单元测试。

---

## 阶段 3：解引用与强/弱更新（约 2-3 天）

### 目标

支持 `*p` 和 `*p = &y`，理解别名导致的更新语义。

### 任务

- [ ] 实现 `denote(place)`：从 root local 出发按投影展开：
  - `Deref`：通过 `points_to` 展开；
  - `Field` / `Index` / `Downcast`：给每个 storage 追加投影。
- [ ] 实现 `points_to(storage)` 替代直接查 map。
- [ ] 更新规则：
  - `denote(dest)` 唯一目标 → `write_strong`：杀掉该目标前缀旧条目，再写入新值；
  - 多个目标 / 含 `Unknown` → `write_weak`：对每个目标 union，不删旧值。
- [ ] 引入 `Storage::{Place(APlace), Unknown}` 与 `Unknown` 语义：
  - `points_to(Unknown) = {Unknown}`；
  - `Unknown` 参与 alias 时一律视为可能别名。
- [ ] 实现 `may_alias(a, b)`：
  - 任一方 denote 含 `Unknown` → true；
  - 两个 place 的 storage 有交集或前缀重叠（`_x` 与 `_x.0`）→ true。

### 验收

- [ ] 测试：`p = &x; *p = &y;` 后 `x` 指向 `y`。
- [ ] 测试：手动构造 `pts[_p] = {_x, _y}`，弱更新后 `_x` 和 `_y` 都指向新值。
- [ ] 测试：`may_alias(*p, _x)` 为 true；`may_alias(_x, _x.0)` 为 true。

### 学到的 Rust

递归/循环处理数据、`clone`、集合运算、`impl`、测试组织。

---

## 阶段 4：CFG 数据流分析（约 2-3 天）

### 目标

从“一条直线”升级到“整个控制流图”。

### 任务

- [ ] 为每个 `BasicBlock` 保存 `entry: AliasState`。
- [ ] 用 worklist（`VecDeque<BasicBlock>`）迭代：
  1. 从 `entry[bb]` 克隆状态；
  2. 依次执行 `apply_statement`；
  3. 执行 `apply_terminator`；
  4. 对每个后继 `entry[succ].join(&state)`，有变化则入队。
- [ ] 注意：**即使 join 后状态无变化，未访问过的后继也要入队**（用 `reached` 标记），否则空状态块永远不被处理。
- [ ] 实现 `join`：逐 key 合并集合；可实现 `JoinSemiLattice` 或自定义 trait。
- [ ] `initial_state`：对每个参数 local，若类型可能含指针，设为 `Unknown`。

### 验收

- [ ] `01_branch.rs` 中：
  ```rust
  let p = if c { &x } else { &y };
  ```
  join 块的 entry 里 `p` 的 points-to 为 `{x, y}`。
- [ ] 写一个带 `loop` / 回边的小用例，确认 worklist 能终止并得到保守结果。
- [ ] 单元测试 `join_unions`。

### 学到的 Rust

`VecDeque`、trait、状态克隆、工作队列算法、循环不变式。

---

## 阶段 5：补齐语句 / Rvalue / 聚合类型（约 3-4 天）

### 目标

让常见 Rust 代码（struct、tuple、数组、enum、cast、常量）不丢信息。

### 任务（按优先级）

- [ ] `Rvalue::Use(op, _)`：
  - `Operand::Copy/Move(place)` 是指针时用 `read`；
  - 整体 move 聚合值时，要搬运字段前缀条目（可先实现简单版本，再补全）。
- [ ] `Rvalue::Cast`：
  - 目标类型不含指针 → 空集；
  - 目标类型含指针但操作数值为空 → 保守写 `Unknown`。
- [ ] `Rvalue::Repeat`（`[x; N]`）与 `AggregateKind::Array`：
  - 数组元素值存放在 `dest[Index]`；
  - 元素是 struct 时，要按字段前缀搬运/合并；
  - 构造前的 operand 求值用快照，避免自赋值覆盖。
- [ ] `AggregateKind::Tuple` / `Adt`：
  - 按 `Field(i)` 分别写入；
  - enum 先加 `Downcast(variant)`；
  - union 保守处理（折叠到基址或整体 Unknown）。
- [ ] `AggregateKind::Closure`：按字段写 upvar；其他未知 `AggregateKind` 一律 `write_unknown`。
- [ ] `Operand::Constant`：
  - 类型不含指针 → 空集；
  - 类型含指针（`&STATIC`、字符串字面量、函数指针等）→ `Unknown`。
- [ ] 语句种类：
  - `StorageLive` / `StorageDead` / `StorageAlloc` → 失效对应 local；
  - `SetDiscriminant` → 清理字段信息；
  - 其他忽略。
- [ ] `eval_rvalue`：
  - `BinaryOp` / `Discriminant` 等标量结果 → 空集；
  - `RawPtr` 取 `denote(place)`；
  - `ThreadLocalRef` / 未知 rvalue → `Unknown`。
- [ ] `type_may_contain_ptr`：
  - 基本类型、`FnDef` → false；
  - `Ref` / `RawPtr` / `FnPtr` / `Box` / `Dynamic` / 闭包 / 协程 → true；
  - `Adt` / `Tuple` / `Array` / `Slice` 递归；
  - 泛型参数 `Param`、关联类型 `Alias`、无法确定的类型 → **保守 true**；
  - 用 `seen` 列表防止递归类型无限递归。

### 验收

- [ ] `struct S { p: &i32 }` 的构造、整体 copy、字段读取结果正确。
- [ ] `[S { p: &x }]` 读 `a[0].p` 能追踪到 `x`。
- [ ] `[x; 2]` 读 `a[0]` 能追踪到 `x`。
- [ ] 单元测试若干。

### 学到的 Rust

复杂 enum 匹配、`ty::TyKind`、`tcx.adt_def`、迭代器 `map`/`flat_map`/`flat_map`、快照避免借用冲突。

---

## 阶段 6：终止符与过程调用（约 2-3 天）

### 目标

遇到函数调用、Drop、内联汇编等终止符时保守但不漏报。

### 任务

- [ ] `TerminatorKind::Call { func, args, destination, .. }`：
  1. 收集 `func` 和每个实参可触及的内存（包括按值传入的聚合结构体字段里的指针、闭包环境中的指针）；
  2. 对这些位置做 `havoc_reachable`：标记 Unknown，并递归追踪其中保存的指针；
  3. 返回目标 place 按**实际 place 类型**（不是 local 根类型）：含指针 → `Unknown`，否则空；
  4. 写入结果用 `write_strong`。
- [ ] `TerminatorKind::Drop { place, .. }`：havoc 该 place 指向的内存及其可达指针。
- [ ] `InlineAsm` / `Yield`：`havoc_all()`。
- [ ] `TailCall { func, args, .. }`：类似 Call 的 havoc，`_0` 置未知。
- [ ] `havoc_reachable` 实现要点：
  - 遇到 `Storage::Unknown` → 保守 `havoc_all()`；
  - 修改前先收集该位置及子字段中保存的指针目标；
  - 用“杀掉前缀 + 插入 Unknown”覆盖整个位置及子字段。
- [ ] 先接受“调用较保守”的结果，后续再优化。

### 验收

- [ ] `let s = S { p: &x }; consume(s);` 分析不崩溃，且被 callee 可能修改的内存被标为保守状态。
- [ ] 两个小测试：
  - 取 `&mut i32` 的调用后，其 pointee 变为 `Unknown`；
  - 无指针参数的调用不污染无关状态。

### 学到的 Rust

迭代器收集、生命周期标注、`Option`、`match` 嵌套、借用检查器与快照。

---

## 阶段 7：输出、测试与收尾（约 1-2 天）

### 任务

- [ ] 实现 `dump_alias_result`：按基本块/语句打印 entry 状态和每条语句后的状态。
- [ ] 实现 `state_before(analysis, location)`：查询某程序点之前的状态。
- [ ] 增加 `MIR_ALIAS_STATE` 环境变量，与 `MIR_ALIAS_FN` 配合只分析指定函数。
- [ ] 建 `testcases/` 若干小文件，最好配一个脚本或集成测试检查关键输出片段。
- [ ] 写 README：
  - 抽象模型：`APlace`、`Storage`、`Unknown`；
  - 强/弱更新规则；
  - 已支持的 MIR 构造与已知限制。

### 验收

- [ ] `cargo test` 全绿。
- [ ] 选 3-5 个 testcase，能逐条解释每条语句后的 points-to 状态以及原因。

### 学到的 Rust

`Debug` 输出、文件/标准输出 I/O、集成测试、文档写作。

---

## 阶段 8（可选）：进阶方向

- [ ] 精度提升：
  - 区分数组常量下标（`arr[0]` vs `arr[1]`）；
  - 已知纯函数（如 `slice::len`、`is_empty`）不 havoc；
  - 更细的 union / 泛型处理。
- [ ] 过程间分析：为被调函数计算形参→返回值摘要。
- [ ] 应用场景：用 `may_alias` 检查 `&mut` 冲突、简化版 borrow checker 实验。
- [ ] 用真实 Rust 小程序跑一遍，统计 `Unknown` 退化比例并改进。

---

## 时间安排与节奏建议

| 阶段 | 建议时间 | 每次编码目标 |
|---|---|---|
| 0 环境 / MIR 打印 | 1 天 | 跑通一个函数的 MIR 打印 |
| 1 APlace / normalize | 2 天 | 先写 Display 和单元测试 |
| 2 最小 points-to | 2-3 天 | 只处理 Assign / Use / Ref |
| 3 deref / 强较弱更新 | 2-3 天 | 先写状态单测，再接 MIR |
| 4 CFG / join | 2-3 天 | 先让 branch 用例 join 正确 |
| 5 聚合 / 语句覆盖 | 3-4 天 | 按类型逐个补，每补一个加测试 |
| 6 调用 / 终止符 | 2-3 天 | 先跑通简单函数调用 |
| 7 输出 / README | 1-2 天 | 整理成可展示成果 |

### 每阶段的“演示时刻”（成就感来源）

- 阶段 0：打印出第一份完整 MIR。
- 阶段 1：看到 `(*_2).0` 被正确归一化。
- 阶段 2：看到 `p -> {x}`、`q -> {x}`。
- 阶段 3：看到 `*p = &y` 后 `x` 的目标被更新。
- 阶段 4：看到 `if` 分支合并后 `p -> {x, y}`。
- 阶段 5：看到 struct/数组里的指针字段也能追踪。
- 阶段 6：看到函数调用后的保守 havoc 不崩溃、不漏。
- 阶段 7：一份完整可重现的 `cargo test` + 输出示例。

## 常见坑提醒

1. **rustc private API 随 nightly 变化**：锁定 toolchain；报错时先看 sysroot 里对应的结构体定义。
2. **数据流 worklist**：`join` 返回 false 不代表后继不用处理，首次访问必须入队（`reached` 标记）。
3. **强更新 vs 弱更新**：单目标才能强更新（先删前缀再写）；多目标只能 union。
4. **聚合值不是“一个指针”**：struct/tuple/array 的字段要按投影分别存 points-to，不能平铺到根。
5. **`denote` 返回的是地址集合，`read`/`points_to` 返回的是地址里存的指针值集合**，两者别混。
6. **自赋值要先快照**：`s = S { p: s.p }` 这类语句要先求值再清目标。
7. **不要早期追求高精度**：先保证 sound（不漏报别名），再逐步减少 `Unknown`。
