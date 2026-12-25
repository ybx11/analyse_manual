//本模块主要记录关于当前在进入bob前后的状态

#![allow(dead_code)]

use std::fmt;
use rustc_mir_dataflow::JoinSemiLattice;
use std::collections::{BTreeMap, BTreeSet};
use crate::trans_place::{Aplace,Proj};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Storage {
    Place(Aplace),
    Unknown,
}

//用来存当前这个内存有可能指向的地址（也就是别名）
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct AliasState {
    pub pts: BTreeMap<Storage, BTreeSet<Storage>>,
}

impl fmt::Display for Storage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Storage::Place(p) => write!(f, "{p}"),
            Storage::Unknown => write!(f, "Unknown"),
        }
    }
}

impl fmt::Display for AliasState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let entries: Vec<_> = self
            .pts
            .iter()
            .filter(|(_, vs)| !vs.is_empty())
            .collect();
        if entries.is_empty() {
            return write!(f, "{{}}");
        }
        write!(f, "{{ ")?;
        for (i, (k, vs)) in entries.iter().enumerate() {
            if i > 0 {
                write!(f, ", ")?;
            }
            write!(f, "{k} -> {{")?;
            for (j, v) in vs.iter().enumerate() {
                if j > 0 {
                    write!(f, ", ")?;
                }
                write!(f, "{v}")?;
            }
            write!(f, "}}")?;
        }
        write!(f, " }}")
    }
}

//引入join运算,将other的映射并入
impl JoinSemiLattice for AliasState{
    fn join(&mut self, other: &Self) -> bool {
        let mut  change_finish = false;
        //entry是一次查找的结果句柄
        for (k,vs) in &other.pts{
            let mat = self.pts.entry(k.clone()).or_default();
            for v in vs{
                change_finish |= mat.insert(v.clone());
            }
        }
        change_finish
    }

}

impl AliasState{
    pub fn new() -> AliasState{
        Self::default()
    }
    //定义用来给出unkbown状态
    pub fn with_unknown() -> Self{
        let mut un = Self::default();
        un.pts.insert(Storage::Unknown, BTreeSet::from([Storage::Unknown]));
        un
    }
    //定义取map函数,键为s
    pub fn points_to(&self, s: &Storage) -> BTreeSet<Storage>{
        if s == &Storage::Unknown {
            return BTreeSet::from([Storage::Unknown]);
        }
        let mut set = self.pts.get(s).cloned().unwrap_or_default();

        //判断一下祖先是unknown则返回unknown
        if let Storage::Place(p) = s{
            if self.ancestor_has_unknown(p){
                set.insert(Storage::Unknown);
            }
        }
        set 
        }

    pub fn ancestor_has_unknown(&self, p: &Aplace) -> bool{
        for i in 0..= p.project.len(){
            let prefix = Aplace{
                local : p.local,
                project : p.project[0..i].to_vec(),
            };
        if let Some(v) = self.pts.get(&Storage::Place(prefix)) {
            if v.contains(&Storage::Unknown){
                return true;
            }
        }
        
        }
        false
    }
    //pts 是一张“位置 → 指针指向哪里”的表，而 denote(place) 是在算“这个 place 表达式对应表里的哪把 key（哪个位置）
    //即使没有 Deref，位置也可能不在 pts 里，可以确保局部变量也能取到对应的set,（因为有新建这个操作）
    pub fn denote(&self,place : &Aplace) ->BTreeSet<Storage>{
        let mut cur = BTreeSet::from([Storage::Place(Aplace::aplace_new(place.local))]);   //使用from要将要转化的用[]括起来

        for proj in &place.project{
            match proj{
                Proj::Deref =>{
                    let mut next = BTreeSet::new();
                    for s in &cur{
                        next.extend(self.points_to(s));
                    }
                    cur = next;
                }
                Proj::Field(i) =>{
                    cur = cur
                            .into_iter()
                            .map(|s| project_to(s, Proj::Field(*i)))
                            .collect();
                }
                Proj::Index =>{
                    cur = cur
                            .into_iter()
                            .map(|s| project_to(s, Proj::Index))
                            .collect();
                }
                Proj::Downcast(v) =>{
                    cur = cur
                            .into_iter()
                            .map(|s| project_to(s, Proj::Downcast(*v)))
                            .collect();
                }
                _ => {}
            }
        }
        cur
    }
    //denote(place) 回答“这个 place 本身在哪” —— 抽象左值地址/lvalue。相当于抽象版的 &place。
    //read(place) 回答“读这个 place 得到的值是什么” —— 抽象右值内容，具体是“这个位置里存的指针可能指向谁”。read = points_to ∘ denote（先求位置，再把每个位置里的指针值取出来求并集）。
    pub fn read(&self, p: &Aplace) -> BTreeSet<Storage>{
        let mut out =BTreeSet::new();
        for s in self.denote(p){
            out.extend(self.points_to(&s));
        }
        out
    }
    //强写入，针对set单一可能性进行强写入，否则进行弱写入
    pub fn write_strong(&mut self, place: &Aplace, set: BTreeSet<Storage>){
        let target = self.denote(place);
        if target.len() == 1 && !target.contains(&Storage::Unknown){
            let t = target.into_iter().next().unwrap();
            self.kill_prefix(&t);
            if !set.is_empty(){
                self.pts.insert(t, set);
            }
        }
        else{
            self.write_targets(&target,&set);
        }
    }

    pub fn write_weak(&mut self, place: &Aplace, set: BTreeSet<Storage>){
        let target = self.denote(place);
        self.write_targets(&target, &set);
    }

    pub fn write_targets(&mut self, target: &BTreeSet<Storage>, set: &BTreeSet<Storage>){
        // 写到 Unknown 目标相当于可能写到任意内存，保守地全部 havoc
        // 关于unknown部分先保留，回头补上，涉及到havoc
        
        for t in target{
            let mut cur = self.points_to(t);
            cur.extend(set.iter().cloned());  //cloned —— 迭代器适配器：当你遍历/消费这个迭代器（collect、for、next 等）时，才对每个 &T 元素调用 clone，产出 T
            if cur.is_empty(){
                self.pts.remove(t);
            }
            else{
                self.pts.insert(t.clone(), cur);
            }
        }
    }

    //删去以target为前缀的条目
    //利用 BTreeMap::retain 做筛选：保留闭包返回 true 的条目，返回 false 的条目被删掉。
    pub fn kill_prefix(&mut self, target: &Storage){
        if let Storage::Place(p) = target{
            self.pts.retain(|k,_| match k{
                Storage::Place(q) => !p.is_prefix_of(q),
                Storage::Unknown => true,
            });
        }
    }
    /// 把 `src` 位置的 points-to 状态强更新复制到 `dst`（含聚合字段的前缀条目）
    pub fn copy_place(&mut self, src:&Aplace, dst: &Aplace){
        let snapshot = self.clone();
        let plan = snapshot.plan_transfer(src,dst);
        self.apply_transfer(plan, true);
    }
    //只读规划函数：它不修改任何状态，只根据当前 AliasState 分析“如果把 src 的值搬到 dst 应该怎么做”
    fn plan_transfer(&self, src:&Aplace, dst: &Aplace)  -> TransferPlan {
        let dst_targets = self.denote(dst);
        //三种情况先标记单先不处理，紧着最基础的处理
        if dst_targets.is_empty() {return TransferPlan::Noop;}

        if dst_targets.contains(&Storage::Unknown){ return TransferPlan::HavocAll;}

        let src_targets = self.denote(src);

        if src_targets.contains(&Storage::Unknown) || src_targets.len() != 1 || dst_targets.len() !=1 {
            return TransferPlan::MarkUnknown(dst_targets.into_iter().collect());
            }
        //现在src和dst都是一对一的
        let src_s = src_targets.iter().next().unwrap();
        let dst_s = dst_targets.iter().next().unwrap();

        let (src_p, dst_p) = match (src_s, dst_s) {
            (Storage::Place(sp), Storage::Place(dp)) => (sp.clone(), dp.clone()),
            _ => {
                return TransferPlan::MarkUnknown(dst_targets.into_iter().collect());
            }
        };

        let root = self.points_to(src_s);

        //从 pts 表里找出源位置 src_p 下面的所有子位置条目（结构体字段、数组下标等），把它们的投影前缀从 src_p 改成 dst_p，收集到 sub 里等待写入。
        let mut sub = Vec::new();
        for (k,v) in &self.pts {
            if let Storage::Place(q) = k {
                if let Some(suffix) = q.strip_prefix(&src_p){
                    if suffix.is_empty(){
                        continue;  
                    }
                    let mut proj = dst_p.project.clone();
                    proj.extend_from_slice(suffix);
                    let new_place = Aplace{
                        local: dst_p.local,
                        project: proj,
                    };
                    sub.push((Storage::Place(new_place),v.clone()));
                }
            }
        }

        TransferPlan::Write { dst: dst_s.clone(), root, sub }

    }

    //接收 plan_transfer 生成的 TransferPlan，根据它是强更新还是弱合并，真正去修改 self.pts
    fn apply_transfer(&mut self, plan: TransferPlan, strong: bool){
        match plan {
            //关于枚举的其他部分先不考虑，后期再补充

            //目前只关注关于Write部分
            TransferPlan::Write { dst, root, sub } => {
                if strong {
                    self.kill_prefix(&dst);
                    if !root.is_empty(){
                        self.pts.insert(dst.clone(), root);
                    }
                    for (k,v) in sub {
                        if !v.is_empty() {
                            self.pts.insert(k, v);
                        }
                    }
                }
                else {
                    if !root.is_empty() {
                        self.pts.entry(dst).or_default().extend(root);
                    }
                    for (k,v) in sub {
                        if !v.is_empty() {
                            self.pts.entry(k).or_default().extend(v);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    //关于遇到StorageLive和StorageDead需要初始化的函数构造
    pub fn invalidate_local(&mut self, local: u32) {
        //相关的key进行清理
        self.pts.retain(|k,_| {
            !matches!(k,Storage::Place(p) if p.local == local)
        } );
        //相关的值也要进行清理
        for val in self.pts.values_mut() {
            val.retain(|s| {
                !matches!(s,Storage::Place(p) if p.local == local)
            });
        }
        //val为空说明没有和他等价的变量，可以删去
        self.pts.retain(|_,vs| !vs.is_empty());

    }

    //判断是否可能互相别名
    pub fn my_alias_ptrs(&self, p:&Aplace, q: &Aplace) -> bool {
        value_may_alias(&self.read(p), &self.read(q))
}
    //两个Place可能存储范围重叠
    pub fn may_alias_places(&self, a: &Aplace, b: &Aplace) -> bool {
        let da = self.denote(a);
        let db = self.denote(b);
        da.iter().any(|x| {
            db.iter().any(|y| match (x,y) {
                (Storage::Unknown,_) | (_,Storage::Unknown) => true,
                (Storage::Place(p), Storage::Place(q)) => {
                    p.is_prefix_of(q) || q.is_prefix_of(p)
                }
            })
        })
    }

    pub fn alias_groups(&self) -> BTreeMap<Storage,BTreeSet<Storage>> {
        let mut groups: BTreeMap<Storage, BTreeSet<Storage>> = BTreeMap::new();

        for src in self.pts.keys() {
            if matches!(src,Storage::Unknown) {
                continue;
            }

            for target in self.points_to(src) {
                groups.entry(target).or_default().insert(src.clone());
            }
        }
        groups
    }

    //从给定的根位置集合出发，把沿途“可达”的所有存储位置都改成 Unknown（信息未知/可能被任意修改）
    //补充为过程间类型的关键部分，到时就要将参数更新，而不是Unknown
    pub fn havoc_reachable(
        &mut self,
        root: BTreeSet<Storage>,
    ) {
        let mut work: Vec<Storage> = root.into_iter().into_iter().collect();
        let mut seen: BTreeSet<Storage> = BTreeSet::new();

        while let Some(s) = work.pop() {
            if !seen.insert(s.clone()) {
                continue;
            }
            if s == Storage::Unknown {
                // Unknown 目标可能指向任意内存
                //所有都有可能被修改
                self.havoc_all();
                return;
            }
            //收集可达的指针集合
            for t in self.points_to(&s ) {
                work.push(t);
            }

            //关于s可能访问的字段
            if let Storage::Place(p) = &s {
                let sub_value: Vec<Storage> = self
                    .pts.iter()
                    .filter(|(k,_)|{
                        matches!(k,Storage::Place(q) if p.is_prefix_of(q))
                    })
                    .flat_map(|(_,vs)| vs.iter().cloned())
                    .collect();
                for t in sub_value {
                    work.push(t);
                }
            }

            //把该位置及其子字段标记成Uknown
            self.kill_prefix(&s);
            self.pts.insert(s.clone(), BTreeSet::from([Storage::Unknown]));
        }
    }

    //给每个部分都添加unknown
    pub fn havoc_all(&mut self) {
        for set in self.pts.values_mut() {
            set.insert(Storage::Unknown);
        }
        self.pts.entry(Storage::Unknown).or_default().insert(Storage::Unknown);
    }

}

enum TransferPlan {
    Noop,
    HavocAll,
    MarkUnknown(Vec<Storage>), //这三个先不进行处理，先处理最基础的
    Write {
        dst: Storage,
        root: BTreeSet<Storage>,
        sub: Vec<(Storage, BTreeSet<Storage>)>,
    },
}

fn project_to(s:Storage, p: Proj) -> Storage {
    match s{
        Storage::Place(pl) => {Storage::Place(pl.push(p))}
        Storage::Unknown => Storage::Unknown
    }
}

//用于对已有的state进行别名分析（即对breeset进行做交集、判断两个place可能重合）
pub fn value_may_alias(a: &BTreeSet<Storage>, b: &BTreeSet<Storage>) -> bool {
    if a.contains(&Storage::Unknown) || b.contains(&Storage::Unknown) {
        return true;
    }
    !a.is_disjoint(b)
}




#[cfg(test)]

mod test1 {
    use super::*;
    use crate::trans_place::{Aplace, Proj};
#[test]
fn  test_with_unknown(){
    let unknown = AliasState::with_unknown();
    dbg!(unknown);
}

}


