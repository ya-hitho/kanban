use kanban::mcp::McpServer;
use kanban::store::Store;

fn main() {
    if let Err(e) = McpServer::new(Store::default()).run_stdio() {
        eprintln!("kanban-mcp: {e}");
        std::process::exit(1);
    }
}
