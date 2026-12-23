#![allow(dead_code, unused_variables, unused_mut)]

struct S { a: i32, b: i32 }

// 约定：p -> {x} 表示 p 可能指向 x；同一集合内的目标互为可能别名；Unknown 与任意位置可能别名
pub fn alias_cases(c: bool, arg: &i32) { // arg -> {Unknown}（外部指针参数初值未知）
    let mut x = 1;
    let mut y = 2;
    let mut z = 3;

    let p = &x;                  // p -> {x}
    let q = p;                   // q -> {x}；p 与 q 别名（都指向 x）
    let r = &x;                  // r -> {x}；p、q、r 三者都可能别名
    let s = &y;                  // s -> {y}；s 与 p/q/r 不别名
    let arg_alias = arg;         // arg_alias -> {Unknown}；与任意位置可能别名

    let mut m = &x;              // m -> {x}
    let m1 = m;                  // m1 -> {x}；m 与 m1 别名
    m = &y;                      // m -> {y}；m 不再指向 x（m1 仍 -> {x}）
    let pp = &mut m;             // pp -> {m}
    *pp = &z;                    // 强更新 m：m -> {z}；pp 仍 -> {m}
    let mv = *pp;                // 读 *pp 得 m 当前值：mv -> {z}；mv 与 m 别名

    let sf = S { a: 1, b: 2 };   // 非指针聚合，sf 本身无指针目标
    let pa = &sf.a;              // pa -> {sf.0}
    let pb = &sf.b;              // pb -> {sf.1}；pa 与 pb 不别名（字段敏感）
    let ps = &sf;                // ps -> {sf}；ps 与 pa/pb 可能别名（前缀重叠）

    let arr = [1, 2, 3];         // 非指针数组
    let ai = 1usize;             // 运行时下标
    let p0 = &arr[0];            // p0 -> {arr[Index]}（常量下标折叠为 Index）
    let pi = &arr[ai];           // pi -> {arr[Index]}；p0 与 pi 可能别名（Index 已合并）

    let bp = if c { &x } else { &y }; // 分支 join：bp -> {x, y}；与 x、y 都可能别名
    let same = &x;               // same -> {x}
    let both = (same, bp);       // both.0 -> {x}，both.1 -> {x, y}；与 same/bp 可能别名

    let mut px = &x;             // px -> {x}
    let mut py = &y;             // py -> {y}
    let pp2 = if c { &mut px } else { &mut py }; // pp2 -> {px, py}
    *pp2 = &z;                   // 多目标弱更新：px -> {x, z}，py -> {y, z}（保留旧值）

    let _ = (q, r, s, arg_alias, m1, pp, mv, pa, pb, ps, p0, pi, bp, both, px, py);
}
