struct Options {
    // Where the output starts on the page, in its own pixels.
    origin: vec2<i32>,
    // For `reduce`, the page pixels for each output pixel.
    reduction: i32,
    // For `blur`, how many pixels to add on each side.
    reach: i32,
    // For `blur`, one pixel along the row or the column.
    step: vec2<i32>,
    deviation: f32,
}
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var<uniform> options: Options;

@vertex
fn cover(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    // One triangle that is larger than the target.
    return vec4(f32((i << 1u) & 2u) * 2.0 - 1.0, f32(i & 2u) * 2.0 - 1.0, 0.0, 1.0);
}

fn load(at: vec2<i32>) -> vec4<f32> {
    return textureLoad(source, clamp(at, vec2(0), vec2<i32>(textureDimensions(source)) - 1), 0);
}

// Average squares of pixels.
@fragment
fn reduce(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let first = (options.origin + vec2<i32>(position.xy)) * options.reduction;
    var sum = vec3(0.0);
    for (var y = 0; y < options.reduction; y++) {
        for (var x = 0; x < options.reduction; x++) {
            sum += load(first + vec2(x, y)).rgb;
        }
    }
    return vec4(sum / f32(options.reduction * options.reduction), 1.0);
}

@fragment
fn blur(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let center = vec2<i32>(position.xy);
    var sum = load(center).rgb;
    var total = 1.0;
    for (var i = 1; i <= options.reach; i++) {
        let distance = f32(i) / options.deviation;
        let weight = exp(-0.5 * distance * distance);
        sum += (load(center + options.step * i).rgb + load(center - options.step * i).rgb) * weight;
        total += 2.0 * weight;
    }
    return vec4(sum / total, 1.0);
}

// Put a finished pass on the page.
@fragment
fn compose(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(source, vec2<i32>(position.xy) - options.origin, 0);
}
