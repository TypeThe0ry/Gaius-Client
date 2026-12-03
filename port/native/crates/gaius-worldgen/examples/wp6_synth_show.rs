//! `wp6_synth_show <cases> <index>...`: prints the configuration of cases (debugging aid of the generic synthetic set).
use gaius_worldgen::features::value::Value;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let text = std::fs::read_to_string(&a[1]).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    for i in &a[2..] {
        let l: Vec<&str> = lines[i.parse::<usize>().unwrap()].split('\t').collect();
        let hex = l[5];
        let bytes: Vec<u8> = (0..hex.len() / 2)
            .map(|k| u8::from_str_radix(&hex[2 * k..2 * k + 2], 16).unwrap())
            .collect();
        println!(
            "{} {} pos {} {} {} seed {}\n{:?}\n",
            l[6],
            l[0],
            l[2],
            l[3],
            l[4],
            l[1],
            Value::decode_gval(&bytes).unwrap()
        );
    }
}
