fn main() {
    let ids: Vec<uuid::Uuid> = (0..1_000_000).map(|_| uuid::Uuid::now_v7()).collect();
    let strs: Vec<String> = ids.iter().map(|u| u.to_string()).collect();
    println!("monotoni (Uuid): {}", ids.windows(2).all(|w| w[0] < w[1]));
    println!("monotoni (stringa): {}", strs.windows(2).all(|w| w[0] < w[1]));
    println!("esempio: {}  ts: {:?}", strs[0], ids[0].get_timestamp().map(|t| t.to_unix()));
}
