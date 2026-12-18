// Shared density for the view and the solar beam.
fn density(p: vec3f, h: f32, detail: bool) -> f32 {
    let storm = g.weather.w;
    let layer = smoothstep(-.07,.15,h) * (1.-smoothstep(.33,.98,h));
    let q = p + vec3f(520.*h,0.,-310.*h);
    let coarse = textureSampleLevel(cloud_map,wrap,q*vec3f(.000126,.000148,.000126)+vec3f(g.cloud_phase.x,0.,g.cloud_phase.y),0.);
    let weather = field(q.xz*.0000503 + g.cover_phase.xy + vec2f(.43,.12)).r;
    var shape = dot(coarse,vec4f(.585,.30,.095,.02));
    shape += .43*(weather-.5) - .26*(1.-layer);
    shape -= .685 - .286*g.weather.z;
    if detail && shape > -.09 {
        let fine = textureSampleLevel(cloud_map,wrap,q/1480. + vec3f(g.cloud_phase.z,0.,g.cloud_phase.w) + g.eye.w*.00077,0.);
        shape += .196 * (fine.g-.52) + .097*(fine.b-.48)+.064*(fine.a-.5);
    }
    return saturate(shape*5.3) * layer * (1. + storm*.27);
}

