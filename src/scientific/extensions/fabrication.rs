//! Discrete design and local geometry adapters, reusing existing curve/mesh tools.
//! SPDX-License-Identifier: MIT OR Apache-2.0
use super::{first, finite, integer, output, point, scalar, setting};
use crate::engine::{as_curve, as_mesh, cancelled, finite_point};
use crate::mesh_tools::{add, len, mul, sub, unit};
use crate::model::{DataType, Mesh, NodeKind as K, NodeSpec, Value, g, i, n};

pub(super) fn spec(kind:K)->Option<&'static NodeSpec>{
    match kind{
        K::ScientificAssemblyConnections=>ext_spec!(
            "格子組み立て・接続表", "数値", "GridArray3d と同じ X 最速、次に Y,Z の0始まり部品ID。正方向の隣接 [部品A,部品B,軸0/1/2]。",
            "discrete assembly adjacency modular blocks 接続 離散要素", Number,
            [i("nx","X 個数",2.,1.,128.),i("ny","Y 個数",2.,1.,128.),i("nz","Z 個数",1.,1.,128.)]
        ),
        K::ScientificCirclePacking=>ext_spec!(
            "折線境界・円パッキング", "点", "閉じたXY折線の内部に等半径の円の中心を決定的な六角格子で配置。円の隙間と境界距離を検証。最密保証なし。",
            "circle packing polygon hex nonoverlap 円 パッキング", Point,
            [g("boundary","閉じたXY折線",DataType::Curve),n("radius","円の半径",1.,0.001,1e6,0.1),
             n("gap","円間の隙間",0.,0.,1e6,0.1),i("count","最大円数",128.,1.,512.)]
        ),
        K::ScientificMeshFrameRods=>ext_spec!(
            "メッシュ辺のフレーム棒", "メッシュ", "一意なメッシュ辺を既存の端面付き Pipe で棒にする。境界のみ又は全辺。各棒は別メッシュで、交差部の和集合は別操作。",
            "mesh edge frame rods pipe lattice フレーム 枠", Mesh,
            [g("mesh","メッシュ",DataType::Mesh),n("radius","棒半径",0.5,0.1,200.,0.1),
             i("sides","断面分割 (4=角形)",12.,3.,32.),i("boundary","0:全辺 1:境界のみ",1.,0.,1.)]
        ),
        K::ScientificLocalDeform=>ext_spec!(
            "影響半径・局所変形", "メッシュ", "中心からの距離で変位を減衰。0:放射状、1:指定方向。中心では指定方向。減衰0:一定、1:線形、2:滑らか。",
            "local mesh deformation soft move attract repel falloff 局所変形 引き寄せ", Mesh,
            [g("mesh","メッシュ",DataType::Mesh),g("center","中心",DataType::Point),
             g("direction","方向/中心での方向",DataType::Point),n("radius","影響半径",10.,0.001,1e6,0.1),
             n("strength","符号付き移動量",1.,-1e6,1e6,0.1),
             i("falloff","減衰 0〜2",2.,0.,2.),i("mode","0:放射 1:方向",0.,0.,1.)]
        ),
        _=>None,
    }
}

fn connections(nx:usize,ny:usize,nz:usize,stop:&dyn Fn()->bool)->Result<Vec<f64>,String>{
    if nx==0 || ny==0 || nz==0 || nx.saturating_mul(ny).saturating_mul(nz)>1024{
        return Err("組み立て部品数は1〜1024です。".into());
    }
    let mut result=Vec::new();
    for z in 0..nz{
        for y in 0..ny{
            for x in 0..nx{
                cancelled(stop)?;
                let id=(z*ny+y)*nx+x;
                for (enabled,offset,axis) in [(x+1<nx,1,0),(y+1<ny,nx,1),(z+1<nz,nx*ny,2)]{
                    if enabled{result.extend([id as f64,(id+offset) as f64,axis as f64]);}
                }
            }
        }
    }
    Ok(result)
}

fn distance_xy(p:[f64;3],a:[f64;3],b:[f64;3])->f64{
    let [dx,dy,_]=sub(b,a);
    let [px,py,_]=sub(p,a);
    let t=((px*dx+py*dy)/(dx*dx+dy*dy)).clamp(0.,1.);
    (px-t*dx).hypot(py-t*dy)
}

fn packing(boundary:&Value,r:f64,gap:f64,limit:usize,stop:&dyn Fn()->bool)->Result<Vec<Value>,String>{
    let Value::Curve(c)=boundary else{return Err("閉じた折線が必要です。".into());};
    if !c.closed || c.points.len()<3 || c.points.len()>257
        || c.geometry.as_ref().is_some_and(|g|!g.as_nurbs().is_some_and(|n|n.degree()==1))
        || !(0.001..=1e6).contains(&r) || !(0. ..=1e6).contains(&gap)
        || !(1..=512).contains(&limit){
        return Err("折線境界・半径・隙間・円数が不正です。".into());
    }
    let mut pts=c.points.clone();
    if pts.first()==pts.last(){pts.pop();}
    if pts.len()<3 || pts.iter().any(|&p|!finite_point(p) || p[2]!=pts[0][2]){
        return Err("同一XY平面上の3点以上を指定してください。".into());
    }
    let first=pts[0];
    pts.push(first);
    if pts.windows(2).any(|w|len(sub(w[1],w[0]))<=1e-9){
        return Err("境界にゼロ長辺があります。".into());
    }
    // Reconstruct the exact polygon being tested, not a curved preview cache.
    let polygon=as_curve(pts[..pts.len()-1].to_vec(),true)?;
    let boundary=polygon.first().ok_or("折線を作成できません。")?;
    let tol=Value::Number(1e-9);
    if !crate::gh_curve_surface::run_item(K::CurveSelfIntersection,&[boundary,&tol],stop)?.is_empty(){
        return Err("自己交差する境界は使えません。".into());
    }
    let minx=pts.iter().map(|p|p[0]).fold(f64::INFINITY,f64::min);
    let maxx=pts.iter().map(|p|p[0]).fold(f64::NEG_INFINITY,f64::max);
    let miny=pts.iter().map(|p|p[1]).fold(f64::INFINITY,f64::min);
    let maxy=pts.iter().map(|p|p[1]).fold(f64::NEG_INFINITY,f64::max);
    let separation=finite(2.*r+gap)?;
    let dx=separation*(1.+1e-12);
    let dy=dx*3_f64.sqrt()/2.;
    let x0=minx+r;
    let y0=miny+r;
    if x0>maxx-r || y0>maxy-r{return Ok(Vec::new());}
    let nx=((maxx-r-x0)/dx).floor()+1.;
    let ny=((maxy-r-y0)/dy).floor()+1.;
    if nx*ny>8192. {return Err("円候補数が上限を超えました。半径を大きくしてください。".into());}
    let mut centers:Vec<[f64;3]>=Vec::new();
    for row in 0..ny as usize{
        for col in 0..nx as usize{
            cancelled(stop)?;
            let p=[x0+dx*(col as f64+0.5*(row%2) as f64),y0+dy*row as f64,first[2]];
            if p[0]>maxx-r || p[1]>maxy-r{continue;}
            let q=Value::Point(p);
            let inside=crate::gh_curve_surface::run_item(K::PointInCurve,&[boundary,&q],stop)?;
            if inside.first().ok_or("内外判定の出力がありません。")?.number()?!=2. {continue;}
            if pts.windows(2).any(|w|distance_xy(p,w[0],w[1])<r){continue;}
            if centers.iter().any(|&q|len(sub(p,q))<separation){continue;}
            centers.push(p);
            if centers.len()==limit{return Ok(centers.into_iter().map(Value::Point).collect());}
        }
    }
    Ok(centers.into_iter().map(Value::Point).collect())
}

fn frame(mesh:&Mesh,r:f64,sides:usize,boundary:bool,stop:&dyn Fn()->bool)->Result<Vec<Value>,String>{
    if !(0.1..=200.).contains(&r) || !(3..=32).contains(&sides) || mesh.triangles.len()>4096{
        return Err("フレーム棒の半径・分割・入力面数が不正です。".into());
    }
    crate::mesh_tools::raw_check(mesh,stop)?;
    let edges=crate::mesh_tools::edge_map(&mesh.triangles,stop)?;
    let count=edges.values().filter(|u|!boundary || u.len()==1).count();
    if count>256{return Err("一度のフレーム棒は256本までです。".into());}
    let mut result=Vec::with_capacity(count);
    let radius=Value::Number(r);
    let sides=Value::Number(sides as f64);
    let caps=Value::Number(1.);
    for ((a,b),uses) in edges{
        cancelled(stop)?;
        if boundary && uses.len()!=1{continue;}
        let curve=as_curve(vec![mesh.vertices[a as usize],mesh.vertices[b as usize]],false)?;
        let path=curve.first().ok_or("辺曲線を作成できません。")?;
        let rods=crate::nodes_shape::run_item(K::Pipe,&[path,&radius,&sides,&caps],stop)?;
        for rod in &rods{
            let Value::Mesh(m)=rod else{return Err("棒の出力がメッシュではありません。".into());};
            if !crate::mesh_fabrication::audit(m,stop)?.closed_oriented(){
                return Err("棒が閉じた向き付きメッシュではありません。".into());
            }
        }
        result.extend(rods);
    }
    Ok(result)
}

#[allow(clippy::too_many_arguments)]
fn deform(source:&Value,center:[f64;3],direction:[f64;3],radius:f64,strength:f64,profile:usize,mode:usize,stop:&dyn Fn()->bool)->Result<Vec<Value>,String>{
    let Value::Mesh(mesh)=source else{return Err("メッシュが必要です。".into());};
    if !(0.001..=1e6).contains(&radius) || strength.abs()>1e6 || profile>2 || mode>1
        || !finite_point(center) || !finite_point(direction){
        return Err("局所変形の範囲・減衰・方向が不正です。".into());
    }
    crate::mesh_tools::raw_check(mesh,stop)?;
    cancelled(stop)?;
    if strength==0.{return Ok(vec![source.clone()]);}
    let direction=unit(direction).ok_or("方向ベクトルがゼロです。")?;
    let mut vertices=Vec::with_capacity(mesh.vertices.len());
    for &p in &mesh.vertices{
        cancelled(stop)?;
        let v=sub(p,center);
        let d=len(v);
        if d>=radius{vertices.push(p);continue;}
        let t=1.-d/radius;
        let weight=match profile{0=>1.,1=>t,_=>t*t*(3.-2.*t)};
        let axis=if mode==1{direction}else{unit(v).unwrap_or(direction)};
        let shift=finite(strength*weight)?;
        if mode==0 && d>1e-12 && d+shift<=0.{
            return Err("放射状の引き寄せで中心を越える頂点があります。".into());
        }
        vertices.push(add(p,mul(axis,shift)));
    }
    as_mesh(Mesh{vertices,triangles:mesh.triangles.clone()},stop)
}

pub(super) fn run(kind:K,lists:&[&[Value]],stop:&dyn Fn()->bool)->Result<Vec<Value>,String>{
    match kind{
        K::ScientificAssemblyConnections=>output(connections(setting(lists,0,128)?,setting(lists,1,128)?,setting(lists,2,128)?,stop)?),
        K::ScientificCirclePacking=>packing(first(lists,0)?,scalar(lists,1)?,scalar(lists,2)?,setting(lists,3,512)?,stop),
        K::ScientificMeshFrameRods=>{
            let Value::Mesh(m)=first(lists,0)? else{return Err("メッシュが必要です。".into());};
            frame(m,scalar(lists,1)?,setting(lists,2,32)?,integer(scalar(lists,3)?,0,1)?==1,stop)
        }
        K::ScientificLocalDeform=>deform(first(lists,0)?,point(lists,1)?,point(lists,2)?,scalar(lists,3)?,scalar(lists,4)?,integer(scalar(lists,5)?,0,2)?,integer(scalar(lists,6)?,0,1)?,stop),
        _=>Err("未知の離散設計・変形ノードです。".into()),
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use std::sync::Arc;
    fn square()->Mesh{Mesh{vertices:vec![[0.,0.,0.],[10.,0.,0.],[10.,10.,0.],[0.,10.,0.]],triangles:vec![[0,1,2],[0,2,3]]}}
    #[test]
    fn grid_connections_match_expected_ids(){
        assert_eq!(connections(2,2,1,&||false).unwrap(),vec![0.,1.,0.,0.,2.,1.,1.,3.,1.,2.,3.,0.]);
        assert!(connections(128,128,1,&||false).is_err());
        assert!(connections(2,2,1,&||true).is_err());
    }
    #[test]
    fn packing_obeys_square_distance(){
        let curve=as_curve(square().vertices,true).unwrap();
        let a=packing(&curve[0],1.,0.2,128,&||false).unwrap();
        assert!(!a.is_empty());
        assert_eq!(a,packing(&curve[0],1.,0.2,128,&||false).unwrap());
        for (j,v) in a.iter().enumerate(){
            let Value::Point(p)=v else{panic!("expected point")};
            assert!((1. ..=9.).contains(&p[0]) && (1. ..=9.).contains(&p[1]));
            for q in &a[..j]{
                let Value::Point(q)=q else{panic!("expected point")};
                assert!(len(sub(*p,*q))>=2.2);
            }
        }
        assert!(packing(&curve[0],1.,0.2,128,&||true).is_err());
    }
    #[test]
    fn square_boundary_has_four_closed_rods(){
        let m=square();
        let rods=frame(&m,0.5,4,true,&||false).unwrap();
        assert_eq!(rods.len(),4);
        assert_eq!(frame(&m,0.5,4,false,&||false).unwrap().len(),5);
        assert!(frame(&m,0.,4,true,&||false).is_err());
    }
    #[test]
    fn local_center_and_outside_invariants(){
        let m=Value::Mesh(Arc::new(square()));
        let d=deform(&m,[0.;3],[0.,0.,1.],5.,2.,2,1,&||false).unwrap();
        let Value::Mesh(result)=&d[0] else{panic!("expected mesh")};
        assert_eq!(result.vertices[0],[0.,0.,2.]);
        assert_eq!(result.vertices[1],[10.,0.,0.]);
        assert_eq!(deform(&m,[0.;3],[0.,0.,1.],5.,0.,0,0,&||false).unwrap(),vec![m]);
    }
}
