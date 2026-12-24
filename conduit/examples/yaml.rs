//! Lê uma lista JSON de mapas e escreve a lista dos YAML deles. Serve para comparar com o PyYAML.
use conduit::nucleo::yaml;
use serde_json::Value;

fn main() {
    let v: Vec<Value> = serde_json::from_reader(std::io::stdin()).unwrap();
    let saida: Vec<Value> = v
        .iter()
        .map(|m| {
            let t = yaml::escrever(m.as_object().unwrap());
            let volta = yaml::ler(&t).map(|x| x == *m).unwrap_or(false);
            serde_json::json!([t, volta])
        })
        .collect();
    serde_json::to_writer(std::io::stdout(), &saida).unwrap();
}
