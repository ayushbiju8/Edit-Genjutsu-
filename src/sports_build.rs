//! Explicitly observed eFHUB Smart snapshots. Base data remains unchanged.
//! Shape validation is not a claim of source authenticity or training math.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all="snake_case")]
pub enum BuildMode { #[default] Base, Smart }
impl BuildMode {
    pub fn is_base(&self)->bool { *self == Self::Base }
    pub fn label(self)-> &'static str { match self {Self::Base=>"base",Self::Smart=>"Smart"} }
}
pub const STATS: [&str;26] = ["attacking_awareness","ball_control","dribbling","tight_possession","low_pass","lofted_pass","finishing","heading","set_piece_taking","curl","defensive_awareness","defensive_engagement","tackling","aggression","gk_awareness","gk_catching","gk_parrying","gk_reflexes","gk_reach","speed","acceleration","kicking_power","jumping","physical_contact","balance","stamina"];
pub const ALLOCATIONS: [&str;10]=["shooting","passing","dribbling","dexterity","lower_body_strength","aerial_strength","defending","gk1","gk2","gk3"];
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct BoosterDisplay {
    pub label:String,
    #[serde(default)] pub enabled:Option<bool>,
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct TrainedSnapshot {
    pub build_mode:BuildMode,
    pub player_id:String,
    pub source_url:String,
    pub checked_date:String,
    pub display_ovr:u16,
    pub points_used:u16,
    pub points_total:u16,
    pub allocations:BTreeMap<String,u16>,
    pub stats:BTreeMap<String,u16>,
    #[serde(default)] pub stat_bonuses:BTreeMap<String,i16>,
    pub listed_skills:String,
    #[serde(default)] pub level:Option<u16>,
    #[serde(default)] pub max_level:Option<u16>,
    #[serde(default)] pub manager_name:Option<String>,
    #[serde(default)] pub manager_playstyle:Option<String>,
    #[serde(default)] pub manager_rating:Option<u16>,
    #[serde(default)] pub manager_proficiencies:BTreeMap<String,u16>,
    #[serde(default)] pub boosters:Vec<BoosterDisplay>,
    #[serde(default)] pub skill_fx_on:Option<bool>,
    #[serde(default)] pub condition:Option<String>,
    #[serde(default)] pub stamina_percent:Option<u16>,
    #[serde(default)] pub capture_sha256:Option<String>,
}
fn plain(s:&str,max:usize)->bool { !s.is_empty() && s==s.trim() && s.chars().count()<=max && !s.chars().any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')) }
impl TrainedSnapshot {
    pub fn validate(&self,card:&crate::sports::SportsCard)->Result<(),String> {
        if self.build_mode!=BuildMode::Smart || self.player_id!=card.efhub_id || self.source_url!=card.url
        || !crate::sports::valid_date(&self.checked_date) || !(1..=150).contains(&self.display_ovr)
        || !(1..=300).contains(&self.points_total) || self.points_total!=self.points_used
        || self.allocations.len()!=ALLOCATIONS.len() || ALLOCATIONS.iter().any(|k| self.allocations.get(*k).is_none_or(|v|*v>100))
        || self.stats.len()!=STATS.len() || STATS.iter().any(|k|self.stats.get(*k).is_none_or(|v|*v>150))
        || self.stat_bonuses.iter().any(|(k,v)|!self.stats.contains_key(k)||*v==0||!(-99..=99).contains(v))
        || self.listed_skills.len()>2000 || (!self.listed_skills.is_empty()&&!self.listed_skills.split(';').all(|v|plain(v.trim(),100)))
        || self.level.is_some_and(|n| !(1..=100).contains(&n)) || self.max_level.is_some_and(|n| !(1..=100).contains(&n))
        || matches!((self.level,self.max_level),(Some(a),Some(b)) if a>b)
        || [&self.manager_name,&self.manager_playstyle,&self.condition].iter().any(|v|v.as_ref().is_some_and(|s|!plain(s,100)))
        || self.manager_rating.is_some_and(|n| n>100) || self.manager_proficiencies.len()>12
        || self.manager_proficiencies.iter().any(|(k,v)|!plain(k,50)||*v>100)
        || self.boosters.len()>2 || self.boosters.iter().any(|b|!plain(&b.label,100))
        || self.stamina_percent.is_some_and(|n|n>100)
        || self.capture_sha256.as_ref().is_some_and(|x|x.len()!=64||!x.bytes().all(|b|b.is_ascii_hexdigit()))
        { return Err("Smart build needs an exact player/source, dated full-point observed snapshot, all 26 attributes, 10 allocations and bounded visible settings".into()); }
        Ok(())
    }
    pub fn skills(&self)->Vec<&str> {self.listed_skills.split(';').map(str::trim).filter(|s|!s.is_empty()).collect()}
}
