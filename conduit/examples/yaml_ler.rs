//! Lê uma lista JSON de textos YAML e escreve o que cada um virou. Serve para comparar com o PyYAML.
use conduit::nucleo::yaml;
use serde_json::{Value, json};

fn main() {
    let v: Vec<String> = serde_json::from_reader(std::io::stdin()).unwrap();
    let r: Vec<Value> = v.iter().map(|t| yaml::ler(t).map_or_else(|e| json!({"erro": format!("{}: {}", e.linha, e.motivo)}), |v| json!({"v": v}))).collect();
    serde_json::to_writer(std::io::stdout(), &r).unwrap();
}
