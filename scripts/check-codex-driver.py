"""Focused Linux driver bench build, local to this worktree.

Needs local test-profile serde, serde_json, toml and sha2 artifacts.
Pulls the two actual drivers and profile code into a small temporary crate
on stdin, leaving out the Hub. Uses stand-ins for unrelated types/functions.
Never invokes a provider. Fails if source markers or deps have changed.
"""
from pathlib import Path
import subprocess, os, tomllib

os.chdir(Path(__file__).resolve().parents[1] / "native/host")
version = tomllib.loads(Path("Cargo.toml").read_text())["package"]["version"]

def part(name, start='', end=''):
    s=Path('src/'+name+'.rs').read_text()
    a=s.index(start) if start else 0
    b=s.index(end,a) if end else len(s)
    return s[a:b]
def mod(name,src):
    return '\npub mod '+name+' {\n'+src+'\n}\n'
core=part('agents/providers/codex/app_server').replace('mod tests;',mod('tests',part('agents/providers/codex/app_server/tests')))
cx=part('agents/providers/codex','','#[cfg(test)]').replace('mod app_server;',mod('app_server',core))
cx=cx.replace('pub mod isolation;',mod('isolation',part('agents/providers/codex/isolation')))
cx=cx.replace('pub mod steer;',mod('steer',part('agents/providers/codex/steer')))
defs='use serde_json::Value;\n'+part('agents/providers/mod','/// Everything about the turn','/// The driver for a thread')
providers=mod('providers',defs+mod('codex',cx))
proc=mod('proc','use std::path::{Path,PathBuf}; mod tests{pub fn note(_: &std::path::Path,_:&str){}}'+part('agents/proc','pub struct RunFile','/// Removes run files')+part('agents/proc','pub fn unique()','pub fn run_dir')+'\npub fn run_dir(_: &Path)->PathBuf { unreachable!() }')
codex=mod('codex','use serde_json::{json,Value};'+part('agents/codex','// Match the Claude','/// Codex.kind:'))
speed=mod('speed','use serde_json::Value;fn variant(_: &Value,_:&str,_:&str)->Option<String>{unreachable!()}'+part('agents/speed','/// How a turn','/// Claude'))
mcpx=mod('mcpx',mod('gen',part('mcpx/gen','pub const CODEX_URL_VAR','/// Every variable')+part('mcpx/gen','pub fn codex_approve','/// The ACP agents'))+mod('svc','#[derive(Debug,Default,Clone)] pub struct Launch {pub codex_args:Vec<String>,pub codex_env:Vec<(String,String)>,pub ids:Vec<String>,pub fingerprint:String}'))
code='#![allow(dead_code)]\nuse bp_plat::plat;\n'+mod('present',mod('keys',part('present/keys','pub fn is_valid_effort','/// Fallback effort')))+mcpx+mod('agents',codex+proc+speed+providers)
grants = ('use serde::{Serialize, Deserialize};\n'
          '#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]\n'
          + part('present/bot_tasks', 'pub enum ApprovalScopeKind', '#[derive')
          + part('present/bot_tasks', '/// Persisted time-boxed', '/// Client-facing view'))
code = code.replace('pub mod present {', 'pub mod present {' + mod('bot_tasks', grants))
actor = Path('../../scripts/fixtures/codex-steer-actor.rs').read_text()
actor += mod('inputs', part('agents/inputs','fn is_att(', 'pub fn b64(')
             + part('agents/inputs','pub fn driver_input(', 'fn picture('))
actor += mod('codex_steer', part('agents/codex_steer'))
code = code.replace('pub mod agents {','pub mod agents {\n'+actor)
code = code.replace('pub mod proc {','pub mod proc { pub fn provider_disabled(_: &str)->bool{false} pub async fn file_work<F:FnOnce()->T,T>(f:F)->Result<T,()>{Ok(f())}')
code = code.replace('pub mod svc {','pub mod svc { pub async fn fingerprint(_: &str,_:&str,_:&str)->String{String::new()}')
code += """
mod copy {pub fn turn_gated(_:bool)->bool{false}}
mod settings {
    pub mod models {pub fn sanitize_model_now(_: &str, m:&str)->String{m.into()}}
    pub mod accounts {pub fn binding_key(_: &str,_:&str)->String{"account".into()}}
    pub mod accounts_hub {pub fn fallback_key(_: &str)->String{"fallback".into()}}
}
mod enterprise { pub mod policy {
    pub const INITIAL_SYNC_WAIT:usize=0;
    pub struct Policy;
    impl Policy {pub fn check_llm(&self,_:&str,_:&str,_:Option<&str>,_:&str)->Result<(),()>{Ok(())}}
    pub async fn wait_for_initial_sync(_: &std::path::Path,_:usize)->Policy {Policy}
}}
"""
deps=Path('target/debug/deps')
args=['rustc','-C','codegen-units=1','--test','--edition=2021','-L','dependency='+str(deps),'-o','target/debug/offline-driver-tests','-']
for lib in ('serde','serde_json','toml','bp_plat','tokio'):
    args.extend(['--extern',lib+'='+str(next(deps.glob('lib'+lib+'-*.rlib')))])
sha=next(path for path in deps.glob("libsha2-*.rlib")
         if "/sha2-0.10." in (deps/(path.stem[3:]+".d")).read_text())
args.extend(["--extern","sha2="+str(sha)])
subprocess.run(args,env=os.environ|{'CARGO_PKG_VERSION':version},input=code,text=True,check=True)
