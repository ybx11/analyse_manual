//analysis.rs：作为桥梁，接收 tcx/Body/单条 mir::Statement 和 &mut AliasState，负责把一句 MIR 翻译成对 state 的操作。
//现针对 StatementKind::Assign(Box<(Place<'tcx>, Rvalue<'tcx>)>)

use std::collections::{BTreeSet, VecDeque};
use std::path::StripPrefixError;
use std::vec;

use rustc_middle::mir::{
    self, AggregateKind, Body, ConstOperand, Location, Operand, Place, Rvalue,
    Statement, StatementKind, Terminator, TerminatorKind,
};
use rustc_middle::ty::{self, Ty, TyCtxt};
use rustc_mir_dataflow::JoinSemiLattice;
use std::io::Write;
   
use crate::state::{AliasState, Storage};
use crate::trans_place::{Aplace, normalize};

#[derive(Clone, Copy)]
pub struct AliasAnalysis<'tcx> {
    pub tcx: TyCtxt<'tcx>,
    pub body: &'tcx Body<'tcx>,
}
pub struct AliasResult {
    pub entry: Vec<AliasState>, 
}

impl<'tcx> AliasAnalysis<'tcx>{
    pub fn new(tcx: TyCtxt<'tcx>, body: &'tcx Body<'tcx>) -> Self {
        Self { tcx, body }
    }

    //对函数参数进行初始化，参数若是指针类型，记录为unknown
    pub fn initial_state(&self) -> AliasState {
        let mut state = AliasState::new();
        for (local, decl) in self.body.local_decls.iter_enumerated() {
            let idx = local.as_usize();
            if idx==0 || idx > self.body.arg_count {
                continue;
            }
            if self.type_may_contain_ptr(decl.ty) {
                state.write_strong(&Aplace::aplace_new(idx as u32), BTreeSet::from([Storage::Unknown]));
            }
        }
        state
    }
    pub fn apply_statement(
        &self,
        state: &mut AliasState,
        statement: &Statement<'tcx>
    ){
        match &statement.kind {
            StatementKind::Assign(assigin)=>{
                let (place,rvalue) = &**assigin;
                self.apply_assign(state,*place,rvalue);
            }

            StatementKind::StorageLive(local) 
            | StatementKind::StorageDead(local)
            | StatementKind::StorageAlloc(local) => {
                state.invalidate_local(local.as_usize() as u32);
            }
            //在模式匹配里，_ 和 .. 都表示“忽略”，但适用位置和忽略的数量不一样。
            //在 struct 模式里：必须用 .. 忽略剩余字段 或StatementKind::SetDiscriminant { place, variant_index: _ }
            //_表示忽略一个值或一个字段，.. 表示忽略所有未列出的剩余项
            StatementKind::SetDiscriminant { place, .. } => {
                let ap = normalize(self.body, **place);
                state.write_strong(&ap, BTreeSet::new());
            }
            _ => {}
        }
    }
    //place不是引用，而rvalue是引用： Place<'tcx> 是 Copy 的轻量句柄；但Rvalue<'tcx> 比较大且不是 Copy；
    //重点关注是否实现了copy
    pub fn apply_assign(&self, state: &mut AliasState, place: Place<'tcx>, rvalue: &Rvalue<'tcx>){
        //将place转化为Aplace
        let dest = normalize(self.body, place);
        //处理右值
        match rvalue{
            Rvalue::Use(Operand::Copy(src) | Operand::Move(src), _) => {
                let scr_ty = src.ty(&self.body.local_decls,self.tcx).ty;
                if self.type_may_contain_ptr(scr_ty) {
                    let scr_ap = normalize(self.body, *src);
                    state.copy_place(&scr_ap,&dest);
                }
                else{
                    //如果不含指针，说明是个常量，那么原来的指向信息就可以清除
                    state.write_strong(&dest, BTreeSet::new());
                }
            }
            Rvalue::Ref(_,_ ,p ) => {
                let ap =normalize(self.body, *p);
                let value = state.denote(&ap);
                state.write_strong(&dest, value);
            }
           //遗留的字段后期补上 
            _ => {}
        }
        }

    //判断是否是指针
    fn type_may_contain_ptr(&self, ty: Ty<'tcx>) -> bool{
            self.type_may_contain_ptr_inner(ty,&mut Vec::new())
        }
    fn type_may_contain_ptr_inner(&self, ty: Ty<'tcx>, seen: &mut Vec<Ty<'tcx>>) ->bool {
        if ty.is_box() || ty.is_any_ptr() {
            return true;
        }
        //if 只检查了类型本身直接就是指针/智能指针的情况
        //还需要考虑类型本身不是指针、但内部字段里可能藏着指针的情况
        false
        }
        //定义终结符带来的别名影响更新到state中去
        pub fn apply_terminator(
            &self,
            state: &mut AliasState,
            terminator: &Terminator<'tcx>,
        ) {
            //关于其他终结符后便再补充，先按照没有这类终结符
            match &terminator.kind {
                TerminatorKind::Call { func, args, destination, ..} => {
                    // 1. 先算参数及闭包环境里可达的指针目标
                    //确定这个call会影响到地址片段
                    let mut roots =self.eval_operand_deep(state, func);
                    for arg in args {
                        roots.extend(self.eval_operand_deep(state, &arg.node));
                    }
                    //2.callee 可能改写这些内存
                    //这一部分应该是完成过程间别名分析的关键部分，后续要实现过程间可以从这里展开
                    if !roots.is_empty() {
                        state.havoc_reachable(roots);
                    }

                    //3.返回值未知（按目标 place 的实际类型判断）
                    let dest = normalize(self.body, *destination);
                    let dest_ty = destination.ty(&self.body.local_decls, self.tcx).ty;

                    let value = if self.type_may_contain_ptr(dest_ty) {
                        BTreeSet::from([Storage::Unknown])
                    }
                    else {
                        BTreeSet::new()
                    };

                    state.write_strong(&dest, value);
                }
                //显式尾调用（become 语法)
                TerminatorKind::TailCall { func, args, .. } => {
                    let mut roots = self.eval_operand_deep(state, func);
                    for arg in args {
                        roots.extend(self.eval_operand_deep(state, &arg.node));
                    }

                    if !roots.is_empty() {
                        state.havoc_reachable(roots);
                    }

                    // tail call 直接返回给当前调用者，_0 的值视为未知
                    let ret_ty = self.body.return_ty();
                    let ret = Aplace::aplace_new(0);
                    let value = if self.type_may_contain_ptr(ret_ty) {
                        BTreeSet::from([Storage::Unknown])
                    } else {
                        BTreeSet::new()
                    };
                    state.write_strong(&ret, value);
                }
                TerminatorKind::Drop { place, .. } => {
                    let ap = normalize(self.body, *place);
                    let roots = state.denote(&ap);
                    state.havoc_reachable(roots);
                }
                TerminatorKind::InlineAsm {..} | TerminatorKind::Yield {..} => {
                    state.havoc_all();
                }
                _ =>{}
            }
        }
        pub fn run(&self)-> AliasResult {
            let body = self.body;
            let n = body.basic_blocks.len();
            //用来存n个块进入前分别的state
            let mut entry = vec![AliasState::new();n];
            let start = mir::START_BLOCK;
            entry[start.as_usize()] = self.initial_state();

            //worklist是创建的队列
            //queued表示是否已经入队；reached表示是否已经处理过
            let mut queued = vec![false;n];
            let mut reached = vec![false;n];
            let mut worklist = VecDeque::new();

            worklist.push_back(start);
            queued[start.as_usize()] = true;
            reached[start.as_usize()] = true;

            //对每一块block 进行分析
            while let Some(bb) = worklist.pop_front() {
                //出队后将标记赋值为false
                queued[bb.as_usize()] = false;

                let mut state = entry[bb.as_usize()].clone();
                let block = &body.basic_blocks[bb];

                //对block的每一个语句采用apply_statement函数更新state
                for stmt in &block.statements {
                    self.apply_statement(&mut state, stmt);
                }

                self.apply_terminator(&mut state, &block.terminator);

                //在对block进行join，得到进入后继前的state
                for succ in block.terminator.successors() {
                    let succs = succ.as_usize(); 
                    let change = entry[succs].join(&state);

                    //未访问的后继必须进行入队
                    if !queued[succs] && (change || !reached[succs]) {
                        queued[succs] = true;
                        reached[succs] =true;
                        worklist.push_back(succ);
                    }
                }
            } 

            AliasResult { entry }
        }

        //补全关于terminal终结符引发的别名，所需要的方法
        /// 读操作数时连同聚合值内部字段中保存的指针一起收集。
        /// 用于过程调用：通过值传递的结构体/闭包里的指针，callee 也能间接写穿。
        fn eval_operand(
            &self,
            state: &AliasState,
            operand: &Operand<'tcx>
        ) ->BTreeSet<Storage> {
            //不含指针类型就跳过
            let ty = operand.ty(&self.body.local_decls, self.tcx);
            if !self.type_may_contain_ptr(ty ) {
                return BTreeSet::new();
            }
            match operand {
                Operand::Copy(p) | Operand::Move(p) => {
                    let ap = normalize(self.body, *p);
                    state.read(&ap)
                }
                Operand::Constant(c) => {
                    //常量指针返回unknown
                  if  self.type_may_contain_ptr(c.ty()) {
                    BTreeSet::from([Storage::Unknown])
                  }
                  else {
                    BTreeSet::new()
                  }
                }
                Operand::RuntimeChecks(_) => {BTreeSet::new()}
            }
        }
        fn eval_operand_deep(
            &self,
            state: &AliasState,
            operand: &Operand<'tcx>,
        ) -> BTreeSet<Storage> {
               let ty = operand.ty(&self.body.local_decls,self.tcx);
               //非指针类型
               if !self.type_may_contain_ptr(ty) || matches!(ty.kind(), ty::FnPtr(..) | ty::FnDef(..)) {
                return BTreeSet::new();
               }
               match operand {
                Operand::Copy(place) | Operand::Move(place) => {
                    let ap = normalize(self.body, *place);
                    let mut out = state.read(&ap);
                    for s in state.denote(&ap) {
                        match s {
                            Storage::Unknown => {
                                out.insert(Storage::Unknown);
                            }
                            Storage::Place(p) => {
                                for(k,vs) in &state.pts {
                                    if let Storage::Place(q) =k {
                                        if p.is_prefix_of(q) {
                                            out.extend(vs.iter().cloned());
                                        }
                                    }
                                }
                            }
                        }
                    }
                    out
                    
                }
                _ => {self.eval_operand(state,operand)}
               }
        }
}

//别名分析的输出
//write!：只写入格式化内容，不自动换行；
//writeln!：在内容末尾自动追加一个换行符 \n。
fn write_alias_target(
    out: &mut dyn std::io::Write,
    state: &AliasState,
) -> std::io::Result<()> {
    let groups = state.alias_groups();
    write!(out, "targets")?;

    if groups.is_empty() {
        return writeln!(out, "{{}}");
    }
    for (i,(target, sources)) in groups.iter().enumerate() {
        if i>0 {
            write!(out, ";")?;
        }

        write!(out, "{target} <- {{")?;
        for (j, src) in sources.iter().enumerate() {
            if j > 0 {
                write!(out, ",")?;
            }
            write!(out,"{src}")?;
        }
        write!(out,"}}")?;
    }
    writeln!(out)
}

pub fn dump_alias_result(
    out: &mut dyn Write,
    analysis: &AliasAnalysis<'_>,
    result: &AliasResult,
) -> std::io::Result<()> {
    let body = analysis.body;

    for (bb,block) in body.basic_blocks.iter_enumerated() {
        writeln!(
            out,
            "[alais] {:?} entry: {}",
            bb,
            result.entry[bb.as_usize()]
        )?;

        let mut state = result.entry[bb.as_usize()].clone();
        for (i,stmt) in block.statements.iter().enumerate() {
            writeln!(out, "stmt {i} {:?}:=>",stmt)?;
            let before = state.clone();
            analysis.apply_statement(&mut state, stmt);
            //最初使用{:?} Debug；结构太过繁琐
            //为这些类型实现简单的Display
            if state != before {
                writeln!(out, "{}",  state)?;
                write_alias_target(out, &state)?;
            }
            
        }
        //关于终止符的处理先搁置，用符号先隔开
        analysis.apply_terminator(&mut state, &block.terminator);
        writeln!(out, "=========terminator==========")?;
    }
    Ok(())

}