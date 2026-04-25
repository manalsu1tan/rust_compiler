fn score(a: i32, b: i32, prefer_left: bool) -> i32 {
    if prefer_left && a >= b {
        return a;
    } else {
        return b;
    }
}

let result = score(1, 2 * 3, false);
result;
