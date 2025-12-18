mod bie { tonic::include_proto!("bie"); }
use std::env;
use bie::bie_node_client::BieNodeClient;
use bie::UpdateAssetRequest;

#[tokio::main]
async fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() != 4 {
        eprintln!("Usage: fund_account <address> <asset> <amount_tokens>");
        eprintln!("Example: fund_account 0x3BEeF877fDc75450E580200A7cA8e1fbdd738a60 USDT 10000");
        std::process::exit(1);
    }

    let address_str = &args[1];
    let asset = &args[2];
    let amount_tokens: f64 = args[3].parse().expect("Invalid amount");

    // 转换为wei格式（18位小数）
    let amount_wei = (amount_tokens * 1e18) as u128;
    let amount_str = amount_wei.to_string();

    // 解析地址
    let addr_clean = address_str.trim_start_matches("0x");
    let addr_bytes = hex::decode(addr_clean).expect("Invalid address format");
    if addr_bytes.len() != 20 {
        eprintln!("Address must be 20 bytes");
        std::process::exit(1);
    }

    let mut addr_array = [0u8; 20];
    addr_array.copy_from_slice(&addr_bytes);

    // 连接到gRPC服务器
    let grpc_url = env::var("GRPC_URL").unwrap_or_else(|_| "http://127.0.0.1:50051".to_string());
    let mut client = BieNodeClient::connect(grpc_url).await.expect("Failed to connect");

    println!("💰 正在充值...");
    println!("   地址: {}", address_str);
    println!("   资产: {}", asset);
    println!("   金额: {} {} ({} wei)", amount_tokens, asset, amount_wei);

    // 调用UpdateAssetBalance
    let request = UpdateAssetRequest {
        address: addr_array.to_vec(),
        asset: asset.clone(),
        amount: amount_str.clone(),
    };

    match client.update_asset_balance(request).await {
        Ok(response) => {
            let resp = response.into_inner();
            if resp.success {
                println!("✅ 充值成功！");
                println!("   地址: {}", address_str);
                println!("   资产: {}", asset);
                println!("   金额: {} {} ({} wei)", amount_tokens, asset, amount_wei);
            } else {
                eprintln!("❌ 充值失败: {}", resp.error);
                std::process::exit(1);
            }
        }
        Err(e) => {
            eprintln!("❌ gRPC错误: {}", e);
            std::process::exit(1);
        }
    }
}

