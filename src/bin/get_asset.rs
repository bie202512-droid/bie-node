use bie_node::mpt::MptStore;
use bie_node::account::AccountManager;

fn parse_addr(hex_str: &str) -> [u8;20] {
    let s = hex_str.trim().trim_start_matches("0x");
    let b = hex::decode(s).expect("bad address hex");
    assert_eq!(b.len(), 20, "bad address length");
    let mut out=[0u8;20]; out.copy_from_slice(&b); out
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: get_asset <address> <asset>\nexample: get_asset 0xaca0062854f1a0ff50b4d5f0e6c6469d5bc56121 USDT");
        std::process::exit(1);
    }
    let addr = parse_addr(&args[1]);
    let asset = &args[2];
    let state_path = std::env::var("STATE_PATH").unwrap_or_else(|_| "bie-state-a".into());
    let store = MptStore::open(&state_path);
    let mgr = AccountManager::new(store);
    let rt = tokio::runtime::Runtime::new().expect("rt");
    let bal = rt.block_on(mgr.get_asset_balance(&addr, asset));
    eprintln!("🔎 [STDOUT] {} balance for 0x{} = {} (wei)", asset, hex::encode(addr), bal);
}
