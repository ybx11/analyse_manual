//本mod主要针对将现有place转化为aplace
//主要原因是想得到方便处理的place，同时消除生命周期<'txc>的影响
//为analysize模块提供工具

use core::fmt;

use rustc_middle::mir::{Body, Place, PlaceElem};
use rustc_middle::ty::{self, Ty};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Proj{
    Deref,
    Field(u32),
    Index,
    Downcast(u32), //表示枚举变体
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Aplace{
    pub local : u32,
    pub project : Vec<Proj>,
}
//优化结果展示形式
impl fmt::Display for Proj {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Proj::Deref => write!(f, ".*"),
            Proj::Field(i) => write!(f,".{i}"),
            Proj::Index => write!(f,"[*]"),
            Proj::Downcast(v) => write!(f,"#{v}"),
        }
    }
}

impl fmt::Display for Aplace {
    fn fmt(&self,f:&mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "_{}",self.local)?;
        for p in &self.project {
            write!(f,"{p}")?;
        }
        Ok(())
    }
}

impl Aplace{

    pub fn aplace_new(local: u32) ->Aplace {
        Aplace { local, project: Vec::new() }
    }
    //a.is_prefix_of(b) 表示 a 是 b 的前缀
    pub fn is_prefix_of(&self, other: &Self) -> bool{
        self.local == other.local && other.project.starts_with(&self.project) //Vec自带的starts_with函数用来判断前缀
    }

    pub fn push(&self, p: Proj) -> Self{
        let mut cy = self.project.clone();
        cy.push(p);
        Self { local: self.local, project: cy }
    }

    //移除self的前缀prefix
    pub fn strip_prefix<'a>(&'a self, prefix: &Self) -> Option<&'a [Proj]>{
        if self.local != prefix.local {
            return None;
        }
        self.project.strip_prefix(prefix.project.as_slice())
    }

}

/// 把 MIR 的 Place 转成 APlace。
///
/// 注意：
/// - `Deref` 保留在 Proj 里，M3 的 denote 再根据 points-to 展开；
/// - 数组/切片下标统一折叠成 `Index`；
/// - union 的字段投影折叠到 union 基址，避免字段重叠导致不 sound；
/// - OpaqueCast/UnwrapUnsafeBinder 只更新类型，不增加投影。
pub fn normalize<'tcx>(body: &Body<'tcx>, place: Place<'tcx>) -> Aplace{
    //最终输出
    let mut apl = Aplace::aplace_new(place.local.as_u32());
    //随着操作记录对应类型
    let mut ty = body.local_decls[place.local].ty;
    
    for elem in place.projection.iter(){
        match elem{
            PlaceElem::Deref=>{
                apl.project.push(Proj::Deref);
                if let Some(middata) = ty.builtin_deref(true){
                    ty = middata;
                }
            }
            PlaceElem::Field(idx, ty_mid )=>{
                //考虑关于union字段，由于都放在同一个位置
                if ty.is_union(){
                    break;  // union 字段共享存储，后续投影折叠到基址
                }
                //一般结构体操作
                apl.project.push(Proj::Field(idx.as_u32()));
                ty = ty_mid;
            }
            PlaceElem::Downcast(_,idx ) => {
                apl.project.push(Proj::Downcast(idx.as_u32()));

            }
            PlaceElem::Index(_)
            | PlaceElem::ConstantIndex { .. }
            |PlaceElem::Subslice { .. } => {
                apl.project.push(Proj::Index);
                if let Some(elem_ty) = ty.builtin_index() {
                    ty = elem_ty;
                }
            }

            PlaceElem::OpaqueCast(t)  | PlaceElem::UnwrapUnsafeBinder(t) => {
                ty = t;
            }
            PlaceElem::PhantomDeref => {
                apl.project.push(Proj::Deref);
            }
            _ =>{}

        };
    }
        
        
    apl
}

