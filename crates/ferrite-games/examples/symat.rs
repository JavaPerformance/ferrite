fn main() {
    let a = u16::from_str_radix(&std::env::args().nth(1).unwrap(), 16).unwrap();
    let p = ferrite_games::demo::project();
    let out = p.build(&p.manifest().unwrap()).unwrap().output;
    println!("{}", ferrite_games::project::symbolize(&out.symbols, a));
}
