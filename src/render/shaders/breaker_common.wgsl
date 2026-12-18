// Switch a breaking lip from a connected sheet to a cloud of droplets
// when the 1.25 m source grid would project across much of the image.
// The two passes share the same trajectory and complementary weights.
fn sheet_fraction(d:f32)->f32 {return smoothstep(1.65,6.45,d);}
fn flight_weight(t:f32,progress:f32)->f32 {
    return smoothstep(0.,.056,t)*(1.-smoothstep(.34,1.,progress));
}

struct History {
    shift:vec2i,
    slot:u32,
    elapsed:f32,
    origin:array<vec4f,SLOTS>, // grid centre relative to chart, age, slab duration
}
