//! Census of a directory of metallibs (e.g. the iOS system ones): every function goes through the
//! census example (same path, run as a child so a panic stays one function's).
//! usage: libcensus DIR [JOBS]   (build `--example census` first; it is looked up beside this binary)
//! Prints `F <lib>\t<function>\t<metallib stage>\t<ok|category>` per function, then totals by stage,
//! by refusal category and by framework. Only names and refusal categories are printed, never shader code.
use metal2vulkan_air::container::{self, FunctionStage, Library};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

fn walk(d: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out)
        } else if p.extension().is_some_and(|x| x == "metallib") {
            out.push(p)
        }
    }
}

/// a short refusal category: the operation name, without names or numbers of the shader
fn category(r: &str) -> String {
    let r = r.split(" ;; ").next().unwrap_or("");
    // `Unsupported("text")`: the text; `air specialize: Kind(Detail {..})`: the kinds
    let q;
    let r = if let Some((a, b)) = r.split_once("(\"") {
        q = format!("{}{}", if a.starts_with("air") { a.to_string() + " " } else { String::new() }, b.split('"').next().unwrap_or(""));
        q.as_str()
    } else if r.starts_with("air ") {
        q = r.replace(['(', '{'], " ").split_whitespace().take(4).collect::<Vec<_>>().join(" ");
        q.as_str()
    } else {
        r
    };
    let mut s = String::new();
    let mut tick = false;
    for c in r.chars() {
        if c == '`' {
            tick = !tick
        } else if !tick {
            s.push(c)
        }
    }
    if let Some(i) = s.find("call to air.") {
        let n: String = s[i + 8..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '.' || *c == '_')
            .collect();
        let parts: Vec<&str> = n
            .split('.')
            .filter(|p| !(p.len() > 1 && (p.starts_with('v') || p.starts_with('f') || p.starts_with('i') || p.starts_with('p')) && p[1..].chars().next().is_some_and(|c| c.is_ascii_digit())))
            .collect();
        return format!("intrinsic {}", parts.join("."));
    }
    let s: String = s.chars().map(|c| if c.is_ascii_digit() { '#' } else { c }).collect();
    let s = s.split(['(', ':', ';']).next().unwrap_or("").trim();
    s.split_whitespace().take(8).collect::<Vec<_>>().join(" ")
}

fn framework(rel: &str) -> String {
    let c: Vec<&str> = rel.split('/').collect();
    c.iter()
        .find(|x| x.ends_with(".framework") || x.ends_with(".app") || x.ends_with(".bundle"))
        .map(|x| x.to_string())
        .unwrap_or_else(|| c[..c.len().saturating_sub(1)].join("/"))
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let root = PathBuf::from(&a[1]);
    let jobs: usize = a.get(2).and_then(|x| x.parse().ok()).unwrap_or(8);
    let census = std::env::current_exe().unwrap().with_file_name("census");
    let mut libs = vec![];
    walk(&root, &mut libs);
    libs.sort();
    let mut work = vec![];
    let mut unreadable = 0;
    for l in &libs {
        let b = std::fs::read(l).unwrap();
        match container::parse(&b) {
            Ok(Library::Metallib(m)) => {
                for f in &m.functions {
                    let st = match f.stage {
                        FunctionStage::Vertex => "vertex",
                        FunctionStage::Fragment => "fragment",
                        FunctionStage::Kernel => "kernel",
                        _ => "other",
                    };
                    work.push((l.clone(), f.name.to_string(), st));
                }
            }
            _ => unreadable += 1,
        }
    }
    let work = Arc::new(Mutex::new(work.into_iter().enumerate().collect::<Vec<_>>()));
    let res = Arc::new(Mutex::new(vec![]));
    let hs: Vec<_> = (0..jobs)
        .map(|_| {
            let (w, r, c, root) = (work.clone(), res.clone(), census.clone(), root.clone());
            std::thread::spawn(move || loop {
                let Some((i, (l, f, st))) = w.lock().unwrap().pop() else { break };
                let o = Command::new(&c).arg(&l).arg(&f).output();
                let line = o
                    .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                    .unwrap_or_default();
                let cat = if line.starts_with("ACCEPT") {
                    "ok".to_string()
                } else if let Some(x) = line.strip_prefix("REFUSE ") {
                    category(x.split_once(' ').map(|p| p.1).unwrap_or(""))
                } else {
                    "census crashed".to_string()
                };
                let rel = l.strip_prefix(&root).unwrap().to_string_lossy().to_string();
                r.lock().unwrap().push((i, rel, f, st, cat));
            })
        })
        .collect();
    for h in hs {
        h.join().unwrap()
    }
    let mut res = Arc::try_unwrap(res).unwrap().into_inner().unwrap();
    res.sort();
    let mut by_st: BTreeMap<&str, (u32, u32)> = BTreeMap::new();
    let mut by_cat: BTreeMap<String, u32> = BTreeMap::new();
    let mut by_fw: BTreeMap<String, (u32, u32)> = BTreeMap::new();
    for (_, rel, f, st, cat) in &res {
        println!("F {rel}\t{f}\t{st}\t{cat}");
        let ok = (cat == "ok") as u32;
        let e = by_st.entry(st).or_default();
        e.0 += 1;
        e.1 += ok;
        let e = by_fw.entry(framework(rel)).or_default();
        e.0 += 1;
        e.1 += ok;
        if ok == 0 {
            *by_cat.entry(format!("{st}: {cat}")).or_default() += 1
        }
    }
    let pc = |n: u32, k: u32| if n == 0 { 0.0 } else { 100.0 * k as f64 / n as f64 };
    println!("libraries {} (not a metallib: {unreadable}), functions {}", libs.len(), res.len());
    for (s, (n, k)) in &by_st {
        println!("STAGE {s} {k}/{n} {:.1}%", pc(*n, *k));
    }
    let mut c: Vec<_> = by_cat.into_iter().collect();
    c.sort_by(|a, b| b.1.cmp(&a.1));
    for (k, n) in c.iter().take(25) {
        println!("CAT {n} {k}");
    }
    let mut w: Vec<_> = by_fw.into_iter().collect();
    w.sort_by(|a, b| b.1 .0.cmp(&a.1 .0));
    for (k, (n, ok)) in w.iter().take(25) {
        println!("FW {n} {:.1}% {k}", pc(*n, *ok));
    }
}
