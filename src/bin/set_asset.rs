mod bie { tonic::include_proto!("bie"); }
use bie::bie_node_client::BieNodeClient;
use bie::UpdateAssetRequest;

fn parse_addr(hex_str: &str) -> [u8;20] {
    let s = hex_str.trim().trim_start_matches("0x");
    let b = hex::decode(s).expect("bad address hex");
    assert_eq!(b.len(), 20, "bad address length");
    let mut out=[0u8;20]; out.copy_from_slice(&b); out
}

fn to_wei(amount_tokens: &str) -> String {
    let v: u128 = amount_tokens.parse().expect("bad amount");
    (v * 1_000_000_000_000_000_000u128).to_string()
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 { eprintln!("usage: set_asset <address> <asset> <amount_tokens>"); std::process::exit(1); }
    let addr = parse_addr(&args[1]);
    let asset = args[2].clone();
    let amount = to_wei(&args[3]);
    let grpc = std::env::var("GRPC_URL").unwrap_or_else(|_| {
        let port = std::env::var("GRPC_PORT").unwrap_or_else(|_| "50051".into());
        format!("http://127.0.0.1:{}", port)
    });
    let mut client = BieNodeClient::connect(grpc).await.expect("connect gRPC");
    let resp = match client.update_asset_balance(UpdateAssetRequest { address: addr.to_vec(), asset: asset.clone(), amount: amount.clone() }).await {
        Ok(r) => r,
        Err(e) => {
            eprintln!("❌ gRPC error: {}", e);
            std::process::exit(1);
        }
    };
    let inner = resp.into_inner();
    if inner.success {
        eprintln!("✅ [STDOUT] set_asset success");
        eprintln!("   Address: {}", args[1]);
        eprintln!("   Asset: {}", asset);
        eprintln!("   Amount: {} tokens ({} wei)", args[3], amount);
    } else {
        eprintln!("❌ [STDOUT] set_asset failed: {}", inner.error);
        std::process::exit(1);
    }
}
