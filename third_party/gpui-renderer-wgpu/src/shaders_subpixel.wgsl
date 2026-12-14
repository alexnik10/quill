// --- subpixel sprites --- //

// Subpixel sprites share the monochrome sprite layout and vertex shader.
// QUILL: they are read as `MonochromeSprite`s, so the Rust `SubpixelSprite`
// must keep the same size and `content_mask` offset. src/ui/rounded_mask_tests.rs
// checks this line against the Rust struct.
// QUILL-LAYOUT SubpixelSprite size=144 mask=56

struct SubpixelSpriteFragmentOutput {
    @location(0) @blend_src(0) foreground: vec4<f32>,
    @location(0) @blend_src(1) alpha: vec4<f32>,
}

@fragment
fn fs_subpixel_sprite(input: MonoSpriteVarying) -> SubpixelSpriteFragmentOutput {
    var sample = textureSample(t_sprite, s_sprite, input.tile_position).rgb;
    if (gamma_params.is_bgr != 0u) {
        sample = sample.bgr;
    }
    let alpha_corrected = apply_contrast_and_gamma_correction3(sample, input.color.rgb, gamma_params.subpixel_enhanced_contrast, gamma_params.gamma_ratios);

    // Alpha clip after using the derivatives.
    if (any(input.clip_distances < vec4<f32>(0.0))) {
        return SubpixelSpriteFragmentOutput(vec4<f32>(0.0), vec4<f32>(0.0));
    }

    var out = SubpixelSpriteFragmentOutput();
    out.foreground = vec4<f32>(input.color.rgb, 1.0);
    var coverage = alpha_corrected;
    if (input.rounded != 0u) {
        let rounded = load_mono_sprite(input.sprite_id).content_mask.rounded;
        coverage *= rounded_mask_coverage(input.position.xy, rounded);
    }
    out.alpha = vec4<f32>(input.color.a * coverage, 1.0);
    return out;
}
