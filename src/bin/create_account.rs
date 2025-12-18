mod bie { tonic::include_proto!("bie"); }
use bie::bie_node_client::BieNodeClient;
use bie::CreateAccountRequest;

fn parse_addr(hex_str: &str) -> [u8;20] {
    let s = hex_str.trim().trim_start_matches("0x");
    let b = hex::decode(s).expect("bad address hex");
    assert_eq!(b.len(), 20, "bad address length");
    let mut out=[0u8;20]; out.copy_from_slice(&b); out
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 { eprintln!("usage: create_account <address> <amount_bie>\nexample: create_account 0x5436a84C523B07DBb72168083b5b503337037F16 50000000"); std::process::exit(1); }
    let addr = parse_addr(&args[1]);
    let amount_tokens: u128 = args[2].parse().expect("bad amount");
    let amount_wei = amount_tokens.saturating_mul(1_000_000_000_000_000_000u128);
    let grpc = std::env::var("GRPC_URL").unwrap_or_else(|_| {
        let port = std::env::var("GRPC_PORT").unwrap_or_else(|_| "50051".into());
        format!("http://127.0.0.1:{}", port)
    });
    let mut client = BieNodeClient::connect(grpc).await.expect("connect gRPC");
    let req = CreateAccountRequest { address: addr.to_vec(), initial_balance: amount_wei.to_string() };
    let resp = client.create_account(req).await.expect("create ok");
    let ok = resp.into_inner().success;
    if ok { eprintln!("✅ [STDOUT] Created account 0x{} with {} BIE ({} wei)", hex::encode(addr), amount_tokens, amount_wei); }
    else { eprintln!("❌ [STDOUT] Create account failed"); }
}
