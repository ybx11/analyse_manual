#![feature(rustc_private)]


extern crate rustc_driver;
extern crate rustc_hir;
extern crate rustc_interface;
extern crate rustc_middle;
extern crate rustc_index;
extern crate rustc_mir_dataflow;

mod trans_place;
mod state;
mod analysis;


use std::io::{self, Write};

use rustc_driver::{Callbacks, Compilation, compiler_entrypoint};
use rustc_hir::def::DefKind;
use rustc_interface::interface::Config;
use rustc_middle::mir::pretty::MirWriter;

use crate::analysis::AliasAnalysis;

//先实现MIR的读取，应该是在body里边

struct DumpCallbacks {
    filter: Option<String>,
}

impl Callbacks for DumpCallbacks {
    fn config(&mut self, config: &mut Config) {
        config.opts.unstable_opts.mir_opt_level = Some(0);
    }
    fn after_analysis<'tcx>(
        &mut self,
        _compiler: &rustc_interface::interface::Compiler,
        tcx: rustc_middle::ty::TyCtxt<'tcx>,
    ) -> Compilation
    {
        let stdout = io::stdout();
        let mut out = stdout.lock();

        //只保留函数、关联函数、和闭包
        for def_id in tcx.mir_keys(()).iter().copied(){
            if !matches!(
                tcx.def_kind(def_id),
                DefKind::Fn | DefKind::AssocFn | DefKind::Closure
            ){
                continue;
            }
            //记录对应函数路径为字符串类型，用以打印标题等
        let path = tcx.def_path_str(def_id.to_def_id());
        if let Some(filter) = &self.filter{
            //不以filter为后缀的直接跳过
            if !path.ends_with(filter){
                continue;
            }
        }
        let body = tcx.optimized_mir(def_id);
        //环境变量为MIR_PRESENT有值时才在终端展示MIR
        if std::env::var_os("MIR_PRESENT").is_some(){
            
            //重要用于输出到终端的打印功能
            //MIR专用打印机
            //MirWriter<'a, 'tcx> 是 rustc_middle::mir::pretty 里提供的 MIR 文本
            let mut mir = Vec::new();
            MirWriter::new(tcx)
                .write_mir_fn(body, &mut mir)
                .unwrap();
            out.write_all(&mir).unwrap();
            writeln!(out).unwrap();
        }


        if std::env::var_os("MIR_ALIAS_STATE").is_some() {
            let analysis = AliasAnalysis::new(tcx, body);
            let result = analysis.run();

            let mut buf = Vec::new();
            analysis::dump_alias_result(&mut buf, &analysis, &result).unwrap();

            out.write(&buf).unwrap();
            writeln!(out).unwrap();
        }


        }
    
        Compilation::Stop
    }
}

fn main() {
    //设置过滤器，查询环境变量是否定义 MIR_ALIAS_FN
    let filter = std::env::var("MIR_ALIAS_FN").ok();
    let at_args:Vec<String> = std::env::args().collect();
    dbg!(&filter);
    dbg!(&at_args);
    compiler_entrypoint(&at_args,&mut DumpCallbacks{filter});
    println!("分析结束！");
}
