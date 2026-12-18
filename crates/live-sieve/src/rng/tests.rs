//! 小随机数生成器：同一个种子出同一串数，范围两头都取得到。

use super::Rng;

#[test]
fn the_same_seed_gives_the_same_numbers_and_ranges_reach_both_ends() {
    let take = |seed| {
        let mut rng = Rng::new(seed);
        (0..8).map(|_| rng.next()).collect::<Vec<u64>>()
    };
    assert_eq!(take(42), take(42));
    assert_ne!(take(42), take(43));
    let mut rng = Rng::new(1);
    let values: Vec<u64> = (0..1_000).map(|_| rng.range(3, 6)).collect();
    assert!(values.iter().all(|v| (3..=6).contains(v)));
    assert!(values.contains(&3) && values.contains(&6));
    assert_eq!(rng.range(9, 2), 9);
}
