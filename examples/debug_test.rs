use claude_agent_sdk::*;
use futures::StreamExt;

#[tokio::main]
async fn main() {
    println!("Testing SDK with debug...");
    
    // Test SDK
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
        match msg {
            Ok(Message::Assistant(a)) => {
                println!("Assistant #{}: model={}", count, a.model);
                for block in &a.content {
                    match block {
                        ContentBlock::Text(t) => println!("  Text: {}", t.text),
                        ContentBlock::Thinking(t) => println!("  Thinking: {}...", &t.thinking[..50.min(t.thinking.len())]),
                        ContentBlock::ToolUse(t) => println!("  ToolUse: {}({})", t.name, t.input),
                        _ => println!("  Other: {:?}", block),
                    }
                }
                // Check if content is in the message field
                if a.content.is_empty() {
                    if let Some(ref msg) = a.message {
                        println!("  (content from message field)");
                        for block in &msg.content {
                            match block {
                                ContentBlock::Text(t) => println!("  Text: {}", t.text),
                                ContentBlock::Thinking(t) => println!("  Thinking: {}...", &t.thinking[..50.min(t.thinking.len())]),
                                _ => println!("  Other: {:?}", block),
                            }
                        }
                    }
                }
            }
            Ok(Message::Result(r)) => {
                println!("Result #{}: session={}, cost=${:.6}, duration={}ms", 
                    count, r.session_id, r.total_cost_usd.unwrap_or(0.0), r.duration_ms);
                if let Some(result) = &r.result {
                    println!("  Result: {}", result);
                }
            }
            Ok(Message::System(s)) => {
                println!("System #{}: subtype={}", count, s.subtype);
            }
            Ok(other) => {
                println!("Other #{}: {:?}", count, other);
            }
            Err(e) => {
                println!("Error #{}: {}", count, e);
            }
        }
        if count > 20 {
            println!("Too many messages, breaking");
            break;
        }
    }
    println!("\nStream ended after {} messages", count);
}
