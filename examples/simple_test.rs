use claude_agent_sdk::*;
use futures::StreamExt;

#[tokio::main]
async fn main() {
    println!("Testing SDK...");
    
    let options = ClaudeAgentOptions::builder()
        .model("mimo-v2.5-pro")
        .max_turns(1)
        .build()
        .unwrap();

    println!("Creating stream...");
    let mut stream = query(
        "What is 2+2? Reply with just the number.",
        Some(options),
        None,
    );

    println!("Polling stream...");
    let mut count = 0;
    while let Some(msg) = stream.next().await {
        count += 1;
        println!("Message #{}: {:?}", count, msg);
        if count > 10 {
            println!("Too many messages, breaking");
            break;
        }
    }
    println!("Stream ended after {} messages", count);
}
