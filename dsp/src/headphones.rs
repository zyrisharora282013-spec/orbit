//! Correction curves for thousands of headphones, from the AutoEq project (MIT licence).
use crate::biquad::Coef;
static DB: &str = include_str!("../../assets/headphones.tsv");
#[derive(Clone, Debug, PartialEq)] pub struct Entry { pub name: &'static str, pub source: &'static str, pub kind: &'static str, preamp: f32, filt: &'static str }
impl Entry {
    pub fn id(&self) -> String { format!("{} [{}, {}]", self.name, self.source, self.kind) }
    pub fn coefs(&self, amount: f32) -> (f32, Vec<Coef>) {
        let v = self.filt.split(';').filter_map(|f| { let mut it = f.get(1..)?.split(',').map(|x| x.parse::<f32>().unwrap_or(0.0)); let (a, b, c) = (it.next()?, it.next()? * amount, it.next()?);
            Some(match &f[..1] { "L" => Coef::low_shelf(a, b, c), "H" => Coef::high_shelf(a, b, c), _ => Coef::peak(a, b, c) }) }).collect();
        (self.preamp * amount, v)
    }
}
pub fn all() -> Vec<Entry> { DB.lines().filter_map(|l| { let mut s = l.split('\t'); Some(Entry { name: s.next()?, source: s.next()?, kind: s.next()?, preamp: s.next()?.parse().ok()?, filt: s.next()? }) }).collect() }
/// Every word must appear in the name; shorter names first.
pub fn search<'a>(db: &'a [Entry], q: &str, max: usize) -> Vec<&'a Entry> {
    let w: Vec<String> = q.to_lowercase().split_whitespace().map(String::from).collect(); if w.is_empty() { return vec![] }
    let mut v: Vec<&Entry> = db.iter().filter(|e| { let n = e.name.to_lowercase(); w.iter().all(|x| n.contains(x.as_str())) }).collect();
    let rank = |s: &str| match s { "oratory1990" => 0, "crinacle" => 1, "Rtings" => 2, _ => 3 };
    v.sort_by_key(|e| (e.name.len(), e.name, rank(e.source))); v.truncate(max); v
}
