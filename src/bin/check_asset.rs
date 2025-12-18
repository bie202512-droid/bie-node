mod bie { tonic::include_proto!("bie"); }
use bie::bie_node_client::BieNodeClient;
use bie::GetAssetBalanceRequest;

fn parse_addr(hex_str: &str) -> [u8;20] {
    let s = hex_str.trim().trim_start_matches("0x");
    let b = hex::decode(s).expect("bad address hex");
    assert_eq!(b.len(), 20, "bad address length");
    let mut out=[0u8;20]; out.copy_from_slice(&b); out
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: check_asset <address> <asset>");
        std::process::exit(1);
    }
    let addr = parse_addr(&args[1]);
    let asset = args[2].clone();
    let grpc = std::env::var("GRPC_URL").unwrap_or_else(|_| {
        let port = std::env::var("GRPC_PORT").unwrap_or_else(|_| "50051".into());
        format!("http://127.0.0.1:{}", port)
    });
    let mut client = BieNodeClient::connect(grpc).await.expect("connect gRPC");
    let resp = client.get_asset_balance(GetAssetBalanceRequest { address: addr.to_vec(), asset }).await.expect("rpc ok");
    let bal = resp.into_inner().balance;
    eprintln!("🔎 [STDOUT] asset balance = {} (wei)", bal);
}
