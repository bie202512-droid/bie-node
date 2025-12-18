mod bie { tonic::include_proto!("bie"); }
use bie::bie_node_client::BieNodeClient;
use bie::SubmitOpRequest;

fn parse_addr(hex_str: &str) -> String {
    let s = hex_str.trim();
    if s.starts_with("0x") { s.to_string() } else { format!("0x{}", s) }
}

fn to_wei(amount_tokens: &str, decimals: u32) -> String {
    let v: u128 = amount_tokens.parse().expect("bad amount");
    let mul = 10u128.pow(decimals);
    v.saturating_mul(mul).to_string()
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 5 {
        eprintln!("usage: transfer_asset <from> <to> <asset> <amount_tokens>\nexample: transfer_asset 0xaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa 0xaca0062854f1a0ff50b4d5f0e6c6469d5bc56121 USDT 10000");
        std::process::exit(1);
    }
    let from = parse_addr(&args[1]);
    let to = parse_addr(&args[2]);
    let asset = args[3].to_string();
    let amount = to_wei(&args[4], 18);

    let grpc = std::env::var("GRPC_URL").unwrap_or_else(|_| {
        let port = std::env::var("GRPC_PORT").unwrap_or_else(|_| "50051".into());
        format!("http://127.0.0.1:{}", port)
    });
    let mut client = BieNodeClient::connect(grpc).await.expect("connect gRPC");
    let mut args_map = std::collections::HashMap::new();
    args_map.insert("from".into(), from.clone());
    args_map.insert("to".into(), to.clone());
    args_map.insert("asset".into(), asset.clone());
    args_map.insert("amount".into(), amount.clone());
    let _ = client.submit_operation(SubmitOpRequest { op_type: "TransferAsset".into(), args: args_map }).await.expect("submit ok");
    eprintln!("✅ [STDOUT] TransferAsset submitted: {} {} from {} to {}", args[4], asset, from, to);
}
