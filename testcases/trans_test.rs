fn trans() {
    let scource : i32 = 55;
    let mid = &scource as *const i32 as usize;
    println!("{mid}");
    let target = mid as *const u64;
}