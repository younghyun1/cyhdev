// Appended to the common tracer only for WebGPU. WebGL2 has no storage textures.
@group(0) @binding(2) var output_image: texture_storage_2d<rgba32float, write>;

@compute @workgroup_size(8, 8)
fn cs_main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id.xy >= vec2<u32>(u.resolution.xy))) { return; }
    textureStore(output_image, id.xy, accumulate(id.xy));
}
