fn foo(x: i32, y: i32) {
    let a = x;
    let p = &a;
    let q = p;
    let _ = *q + y;
}

fn add(x: i32,y:i32) -> i32{
    x+y
}

fn test() {
    let a = 1;
    let b = &a;
    let c = b;
}
