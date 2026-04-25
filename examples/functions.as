fn add(a: i32, b: i32) -> i32 { return a + b; }

fn max(a: i32, b: i32) -> i32 {
    if a < b {
        return b;
    } else {
        return a;
    }
}

let answer = max(add(20, 22), 30);
answer;
