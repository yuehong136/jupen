fn main() {
    println!("锁屏：{}，空闲：{:?}", platform::passage::locked(), platform::passage::idle());
}
