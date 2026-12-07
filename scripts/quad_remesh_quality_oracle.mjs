// Independent small-mesh quality oracle, no NODES implementation import.
// Node.js standard library only; not a production remesher.
import { readFileSync } from 'node:fs';

function quadQualityOracle(input) {
  const EPS=1e-10;
  const sub=(a,b)=>a.map((x,i)=>x-b[i]);
  const add=(a,b)=>a.map((x,i)=>x+b[i]);
  const mul=(a,s)=>a.map(x=>x*s);
  const dot=(a,b)=>a.reduce((s,x,i)=>s+x*b[i],0);
  const cross=(a,b)=>[a[1]*b[2]-a[2]*b[1],a[2]*b[0]-a[0]*b[2],a[0]*b[1]-a[1]*b[0]];
  const len=a=>Math.hypot(...a);
  const unit=a=>mul(a,1/len(a));
  const angle=(a,b)=>Math.acos(Math.max(-1,Math.min(1,dot(a,b))))*180/Math.PI;
  const mix=(a,b,t)=>add(a,mul(sub(b,a),t));
  const centroid=t=>mul(t.reduce(add),1/3);
  const fail=m=>{throw new Error(m);};
  const key=(a,b)=>`${Math.min(a,b)},${Math.max(a,b)}`;
  const segDist=(p,a,b)=>{
    const d=sub(b,a);
    const t=Math.max(0,Math.min(1,dot(sub(p,a),d)/dot(d,d)));
    return len(sub(p,mix(a,b,t)));
  };
  // Independent projection-and-edge minimum, not a correspondence/UV metric.
  function triDist(p,t){
    const [a,b,c]=t;
    const n=cross(sub(b,a),sub(c,a));
    const signed=dot(sub(p,a),n)/dot(n,n);
    const q=sub(p,mul(n,signed));
    if(t.every((v,i)=>dot(cross(sub(t[(i+1)%3],v),sub(q,v)),n)>=-EPS*dot(n,n))){
      return Math.abs(signed)*len(n);
    }
    return Math.min(segDist(p,a,b),segDist(p,b,c),segDist(p,c,a));
  }
  function analyze(mesh,featureAngle){
    const {vertices:v,faces:f}=mesh;
    if(!Array.isArray(v)||!Array.isArray(f)||!f.length||v.length>10000||f.length>2000||
       v.some(p=>!Array.isArray(p)||p.length!==3||p.some(x=>!Number.isFinite(x))))fail("invalid or oversized mesh");
    const edges=new Map(),used=new Set(),seen=new Set(),triangles=[],areas=[];
    let quads=0,minEdgeRatio=1,minCornerSine=1,maxWarp=0;
    for(const face of f){
      if(!Array.isArray(face)||![3,4].includes(face.length)||new Set(face).size!==face.length||
         face.some(i=>!Number.isInteger(i)||i<0||i>=v.length))fail("invalid face");
      const faceKey=[...face].sort((a,b)=>a-b).join(",");
      if(seen.has(faceKey))fail("duplicate face");
      seen.add(faceKey);
      face.forEach(i=>used.add(i));
      const p=face.map(i=>v[i]);
      const tris=face.length===4?[[p[0],p[1],p[2]],[p[0],p[2],p[3]]]:[p];
      const ns=tris.map(t=>cross(sub(t[1],t[0]),sub(t[2],t[0])));
      if(ns.some(n=>!Number.isFinite(len(n))||len(n)<=0))fail("degenerate triangle");
      const area=ns.reduce((s,n)=>s+len(n)/2,0);
      const normal=unit(ns.reduce(add));
      if(normal.some(x=>!Number.isFinite(x)))fail("cancelled face normal");
      areas.push(area);
      for(let i=0;i<tris.length;i++)triangles.push({p:tris[i],n:unit(ns[i])});
      if(face.length===4){
        quads++;
        const lengths=p.map((x,i)=>len(sub(p[(i+1)%4],x)));
        minEdgeRatio=Math.min(minEdgeRatio,Math.min(...lengths)/Math.max(...lengths));
        maxWarp=Math.max(maxWarp,angle(unit(ns[0]),unit(ns[1])));
        for(let i=0;i<4;i++){
          const a=sub(p[(i+1)%4],p[i]),b=sub(p[(i+3)%4],p[i]);
          minCornerSine=Math.min(minCornerSine,dot(normal,cross(a,b))/(len(a)*len(b)));
        }
      }
      for(let i=0;i<face.length;i++){
        const a=face[i],b=face[(i+1)%face.length],k=key(a,b);
        if(!edges.has(k))edges.set(k,[]);
        edges.get(k).push({a,b,normal});
      }
    }
    const boundary=[],features=[],adj=new Map(),degree=new Map(),boundaryVertices=new Set();
    let nonManifoldEdges=0,windingConflicts=0;
    for(const uses of edges.values()){
      const {a,b}=uses[0];
      degree.set(a,(degree.get(a)||0)+1);degree.set(b,(degree.get(b)||0)+1);
      if(uses.length===1){
        boundary.push([v[a],v[b]]);boundaryVertices.add(a);boundaryVertices.add(b);
        for(const [x,y] of [[a,b],[b,a]]){
          if(!adj.has(x))adj.set(x,[]);
          adj.get(x).push(y);
        }
      }else if(uses.length===2){
        if(uses[0].a===uses[1].a)windingConflicts++;
        if(angle(uses[0].normal,uses[1].normal)+EPS>=featureAngle)features.push([v[a],v[b]]);
      }else nonManifoldEdges++;
    }
    let loops=0;
    const visited=new Set();
    for(const a of adj.keys()){
      if(visited.has(a))continue;
      let closed=true;
      const todo=[a];
      while(todo.length){
        const i=todo.pop();
        if(visited.has(i))continue;
        visited.add(i);
        if(adj.get(i).length!==2)closed=false;
        todo.push(...adj.get(i));
      }
      if(closed)loops++;
    }
    const mean=areas.reduce((a,b)=>a+b,0)/areas.length;
    const cv=Math.sqrt(areas.reduce((s,a)=>s+(a-mean)**2,0)/areas.length)/mean;
    return {triangles,boundary,features,metrics:{
      vertices:v.length,faces:f.length,quadCount:quads,quadFraction:quads/f.length,
      minQuadEdgeRatio:quads?minEdgeRatio:null,minQuadCornerSine:quads?minCornerSine:null,
      maxQuadWarpDeg:quads?maxWarp:null,faceAreaCV:cv,
      boundaryEdges:boundary.length,boundaryLoops:loops,
      irregularBoundaryVertices:[...adj.values()].filter(a=>a.length!==2).length,
      sharpEdges:features.length,nonManifoldEdges,windingConflicts,unusedVertices:v.length-used.size,
      euler:used.size-edges.size+f.length,
      extraordinaryInteriorVertices:[...degree].filter(([i,d])=>!boundaryVertices.has(i)&&d!==4).length
    }};
  }
  function samples(t){
    const out=[];
    // Fixed barycentric subdivision, includes vertices, edge points and centroid.
    for(let i=0;i<=4;i++)for(let j=0;j<=4-i;j++)
      out.push(add(add(mul(t[0],1-(i+j)/4),mul(t[1],i/4)),mul(t[2],j/4)));
    out.push(centroid(t));
    return out;
  }
  function directed(a,b){
    let max=0,sum=0,count=0,maxNormal=0;
    for(const t of a){
      for(const p of samples(t.p)){
        let d=Infinity;
        for(const u of b)d=Math.min(d,triDist(p,u.p));
        max=Math.max(max,d);sum+=d*d;count++;
      }
      const p=centroid(t.p);
      let best=Infinity,bestAngle=180;
      for(const u of b){
        const d=triDist(p,u.p),theta=angle(t.n,u.n);
        if(d<best-EPS){best=d;bestAngle=theta;}
        else if(Math.abs(d-best)<=EPS){best=Math.min(best,d);bestAngle=Math.min(bestAngle,theta);}
      }
      maxNormal=Math.max(maxNormal,bestAngle);
    }
    return {max,rms:Math.sqrt(sum/count),samples:count,maxCentroidNormalDeg:maxNormal};
  }
  function segmentDirected(a,b){
    if(!a.length||!b.length)return null;
    let max=0;
    for(const [p,q] of a)for(let i=0;i<=4;i++){
      const x=mix(p,q,i/4);
      let d=Infinity;
      for(const [r,s] of b)d=Math.min(d,segDist(x,r,s));
      max=Math.max(max,d);
    }
    return max;
  }
  function segments(a,b){
    const forward=segmentDirected(a,b),reverse=segmentDirected(b,a);
    return {emptyMismatch:(!a.length)!==(!b.length),sourceToOutput:forward,outputToSource:reverse,
      sampledMax:!a.length&&!b.length?0:forward===null||reverse===null?null:Math.max(forward,reverse)};
  }
  function evaluate({source,output,target=null,featureAngleDeg=45}){
    if(!Number.isFinite(featureAngleDeg)||featureAngleDeg<=0||featureAngleDeg>180||
       (target!==null&&(!Number.isInteger(target)||target<=0)))fail("invalid options");
    const a=analyze(source,featureAngleDeg),b=analyze(output,featureAngleDeg);
    if(a.triangles.length*b.triangles.length>1000000)fail("oracle work budget exceeded");
    const forward=directed(a.triangles,b.triangles),reverse=directed(b.triangles,a.triangles);
    return {source:a.metrics,output:b.metrics,target,
      targetRelativeError:target===null?null:Math.abs(b.metrics.quadCount-target)/target,
      shape:{sourceToOutput:forward,outputToSource:reverse,sampledMax:Math.max(forward.max,reverse.max)},
      boundary:segments(a.boundary,b.boundary),features:segments(a.features,b.features)};
  }
  if(input!==undefined)return evaluate(input);
  const near=(a,b,t=1e-8)=>{if(!Number.isFinite(a)||Math.abs(a-b)>t)fail(`expected ${b}, got ${a}`);};
  const eq=(a,b)=>{if(a!==b)fail(`expected ${b}, got ${a}`);};
  const mesh=(vertices,faces)=>({vertices,faces});
  const square=mesh([[0,0,0],[1,0,0],[1,1,0],[0,1,0]],[[0,1,2,3]]);
  const tri=m=>mesh(m.vertices,m.faces.flatMap(f=>f.length===4?[[f[0],f[1],f[2]],[f[0],f[2],f[3]]]:[f]));
  const rectangle=mesh([[0,0,0],[10,0,0],[10,1,0],[0,1,0]],[[0,1,2,3]]);
  const cube=mesh([[0,0,0],[1,0,0],[1,1,0],[0,1,0],[0,0,1],[1,0,1],[1,1,1],[0,1,1]],
    [[0,3,2,1],[4,5,6,7],[0,1,5,4],[1,2,6,5],[2,3,7,6],[3,0,4,7]]);
  // Independent geometric reference for exact triangle partition; not Rust output.
  function partition(m){
    const vertices=m.vertices.map(p=>[...p]),faces=[],midpoints=new Map();
    const midpoint=(a,b)=>{
      const k=key(a,b);
      if(!midpoints.has(k)){midpoints.set(k,vertices.length);vertices.push(mix(vertices[a],vertices[b],0.5));}
      return midpoints.get(k);
    };
    for(const [a,b,c] of m.faces){
      const ab=midpoint(a,b),bc=midpoint(b,c),ca=midpoint(c,a),g=vertices.length;
      vertices.push(centroid([vertices[a],vertices[b],vertices[c]]));
      faces.push([a,ab,g,ca],[b,bc,g,ab],[c,ca,g,bc]);
    }
    return mesh(vertices,faces);
  }
  const ring=mesh([[0,0,0],[1,0,0],[1,1,0],[0,1,0],[.25,.25,0],[.75,.25,0],[.75,.75,0],[.25,.75,0]],
    [[0,1,5,4],[1,2,6,5],[2,3,7,6],[3,0,4,7]]);
  const cap=mesh([...square.vertices,[.5,.5,1]],[[0,1,4],[1,2,4],[2,3,4],[3,0,4]]);
  const warped=mesh([[0,0,0],[1,0,0],[1,1,1],[0,1,0]],[[0,1,2,3]]);
  const results={};
  const run=(name,source,output,target,check)=>{
    const r=evaluate({source,output,target});check(r);results[name]=r;
  };
  run("square",tri(square),square,1,r=>{
    eq(r.output.quadFraction,1);eq(r.output.boundaryLoops,1);near(r.shape.sampledMax,0);
    near(r.boundary.sampledMax,0);near(r.output.minQuadEdgeRatio,1);near(r.output.minQuadCornerSine,1);near(r.output.faceAreaCV,0);
  });
  run("thin_rectangle",tri(rectangle),rectangle,1,r=>{near(r.output.minQuadEdgeRatio,.1);near(r.shape.sampledMax,0);});
  run("reversed_normal",tri(square),mesh(square.vertices,[[0,3,2,1]]),1,r=>{
    near(r.shape.sampledMax,0);near(r.shape.sourceToOutput.maxCentroidNormalDeg,180);
  });
  run("cube_ideal",tri(cube),cube,6,r=>{
    eq(r.output.euler,2);eq(r.output.boundaryLoops,0);eq(r.output.sharpEdges,12);
    near(r.features.sampledMax,0);near(r.shape.sampledMax,0);near(r.output.minQuadEdgeRatio,1);
  });
  run("cube_partition_reference",tri(cube),partition(tri(cube)),6,r=>{
    eq(r.output.faces,36);eq(r.output.vertices,38);eq(r.output.euler,2);
    eq(r.output.boundaryEdges,0);eq(r.output.sharpEdges,24);near(r.features.sampledMax,0);
    near(r.shape.sampledMax,0);near(r.targetRelativeError,5);
    // 12 centroid vertices have degree 3; 4 original corners have degree 5.
    eq(r.output.extraordinaryInteriorVertices,16);
  });
  run("filled_hole",tri(ring),square,1,r=>{
    eq(r.source.boundaryLoops,2);eq(r.output.boundaryLoops,1);near(r.boundary.sourceToOutput,.25);
    near(r.shape.outputToSource.max,.25);eq(r.source.euler,0);eq(r.output.euler,1);
  });
  run("flattened_peak",cap,square,1,r=>{
    near(r.boundary.sampledMax,0);near(r.shape.sourceToOutput.max,1);eq(r.output.quadFraction,1);
  });
  run("warped_quad",tri(warped),warped,1,r=>{
    near(r.shape.sampledMax,0);near(r.output.maxQuadWarpDeg,60);
  });
  let rejected=false;
  try{evaluate({source:square,output:mesh(square.vertices,[[0,1,1,3]])});}catch{rejected=true;}
  eq(rejected,true);
  return {passed:9,results};
}

const args = process.argv.slice(2);
if (args.length === 1 && args[0] === '--self-test') {
  console.log(JSON.stringify(quadQualityOracle(), null, 2));
} else if (args.length === 1) {
  console.log(JSON.stringify(quadQualityOracle(JSON.parse(readFileSync(args[0], 'utf8'))), null, 2));
} else {
  throw new Error('Usage: node scripts/quad_remesh_quality_oracle.mjs --self-test | pair.json');
}
