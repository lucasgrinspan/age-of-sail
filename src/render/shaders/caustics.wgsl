// Project a regular lattice of small water patches along *refracted*
// sunlight. A patch contributes incident flux / projected area. Overlaps
// add, resolving folds in the light field without inverse ray selection.
struct Footprint {
    @builtin(position) clip:vec4f,
    @location(0) incident:vec2f,
    @location(1) visibility:f32,
}

@vertex fn bend(@builtin(vertex_index) id:u32,@builtin(instance_index) tile:u32)->Footprint {
    let cell=vec2u(id%73u,id/73u)+vec2u(tile%8u,tile/8u)*72u;
    let dx=LIGHT_AREA/576.;
    let center=light_origin();
    let rest=center+(vec2f(cell)-288.)*dx;
    let a=displacement(rest,dx,0);
    let b=displacement(rest,dx,1);
    let c=displacement(rest,dx,2);
    let d=displacement(rest,dx,3);
    let drift=a+b+c+d;
    var slope=join_gradient(rest,dx);
    var short=vec2f(0.);
    for (var band=0;band<4;band++) {
        let lod=max(0.,log2(.80*dx*256./g.lengths[band]));
        let raw=textureSampleLevel(ocean_s,wrap,rest/g.lengths[band],band,lod);
        if band<2 { slope+=coastal(rest,dx,band+2,raw).xy; }
        else { short+=raw.xy; }
    }
    let xz=rest+drift.xz;
    let bank=runup(xz);
    slope=surf_slope(slope,bank)+short*sqrt(surf_detail(bank))+textureSampleLevel(wake_field,edge,wake_pos(xz),0.).zw;
    let y=surf_level(g.weather.x+a.y+b.y,bank)+(c.y+d.y)*surf_detail(bank)+wakes(xz).x;
    let normal=normalize(vec3f(-slope.x,1.,-slope.y));
    let transmitted=refract(-g.sun.xyz,normal,1./1.333);
    let path=transmitted.xz/max(.46,-transmitted.y);
    let depth=max(.14,chart_depth(xz+path*clamp(chart_depth(xz)+y,0.,7.))+y);
    let ground=(xz-center)+path*depth;
    let point=vec3f(xz.x,y,xz.y);
    let shade=occlusion(point)*cloud_shadow(point);
    return Footprint(vec4f(ground*vec2f(2.,-2.)/LIGHT_AREA,0.,1.),rest-center,shade);
}
@fragment fn focus(i:Footprint)->@location(0) f32 {
    let dx=dpdx(i.incident);
    let dy=dpdy(i.incident);
    let area=abs(dx.x*dy.y-dx.y*dy.x);
    let flux=area*sqr(1024./LIGHT_AREA);
    return min(6.,flux)*i.visibility;
}
