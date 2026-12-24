//! Lê um workspace e grava em outra pasta. Serve para comparar com o Conduit 1.
use conduit::nucleo::disco::Disco;
use std::path::Path;

fn main() {
    let v: Vec<String> = std::env::args().skip(1).collect();
    let conta = Path::new(&v[2]);
    let (a, avisos) = Disco::novo(Path::new(&v[0]), conta).ler();
    let r = Disco::novo(Path::new(&v[1]), conta).gravar(&a).unwrap();
    // De volta na pasta de origem: nada pode mudar.
    let mut d = Disco::novo(Path::new(&v[0]), conta);
    let (b, _) = d.ler();
    println!("{:?} | {:?} | na origem: {:?}", avisos, r, d.gravar(&b).unwrap());
}
