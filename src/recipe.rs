//! Offline editor and preparation of a thermal recipe. Does not write hardware.
use std::{path::Path,io::Write,fs::OpenOptions};
#[derive(Clone,Copy,Debug)]
pub struct Segment{pub target_c:f64,pub minutes:f64}
#[derive(Clone,Debug)]
pub struct Recipe{pub initial_c:f64,pub segments:Vec<Segment>}
impl Default for Recipe{fn default()->Self{Self{initial_c:25.,segments:vec![Segment{target_c:500.,minutes:475.},Segment{target_c:500.,minutes:10.},Segment{target_c:25.,minutes:475.}]}}}
impl Recipe{
    pub fn preview(&self)->Result<Vec<[f64;2]>,String>{
        if !self.initial_c.is_finite()||!(-100.0..=1500.0).contains(&self.initial_c)||self.segments.is_empty()||self.segments.len()>9{return Err("Temperatura inicial o número de segmentos inválidos (1–9)".into());}
        let mut t=0.;let mut points=vec![[0.,self.initial_c]];
        for s in &self.segments{
            if !(-100.0..=1500.0).contains(&s.target_c)||!s.minutes.is_finite()||s.minutes<=0.||s.minutes>9999.{return Err("Temperatura/duración de segmento inválida".into());}
            t+=s.minutes;points.push([t,s.target_c]);
        }Ok(points)
    }
    pub fn from_profile(p:crate::thermal::Profile)->Result<Self,String>{
        p.points()?;
        let mut segments=vec![Segment{target_c:p.maximum_c,minutes:(p.maximum_c-p.minimum_c)/p.heating_c_min}];
        if p.hold_min>0.{segments.push(Segment{target_c:p.maximum_c,minutes:p.hold_min});}
        segments.push(Segment{target_c:p.minimum_c,minutes:(p.maximum_c-p.minimum_c)/p.cooling_c_min});
        let r=Self{initial_c:p.minimum_c,segments};r.preview()?;Ok(r)
    }
    pub fn save(&self,path:&Path)->Result<(),String>{
        self.preview()?;
        let mut f=OpenOptions::new().write(true).create_new(true).open(path).map_err(|e|e.to_string())?;
        writeln!(f,"LCR_RECIPE_1\ninitial_c={}",self.initial_c).map_err(|e|e.to_string())?;
        for s in &self.segments{writeln!(f,"{},{}",s.target_c,s.minutes).map_err(|e|e.to_string())?;}
        f.flush().map_err(|e|e.to_string())
    }
    pub fn load(path:&Path)->Result<Self,String>{
        if std::fs::metadata(path).map_err(|e|e.to_string())?.len()>65536{return Err("Receta demasiado grande".into());}
        let txt=std::fs::read_to_string(path).map_err(|e|e.to_string())?;
        let mut lines=txt.lines();if lines.next()!=Some("LCR_RECIPE_1"){return Err("Formato inválido".into());}
        let parse=|s:&str|s.parse::<f64>().map_err(|_|"Número inválido".to_owned());
        let initial_c=parse(lines.next().and_then(|s|s.strip_prefix("initial_c=")).ok_or("Falta inicial")?)?;
        let mut segments=vec![];
        for l in lines{let(a,b)=l.split_once(',').ok_or("Segmento inválido")?;segments.push(Segment{target_c:parse(a)?,minutes:parse(b)?});}
        let recipe=Self{initial_c,segments};recipe.preview()?;Ok(recipe)
    }
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn preview(){let r=Recipe::default();let p=r.preview().unwrap();assert_eq!(p[3],[960.,25.]);}
    #[test]fn invalid(){let mut r=Recipe::default();r.segments[0].minutes=0.;assert!(r.preview().is_err());}
}
