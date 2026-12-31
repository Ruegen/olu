use anyhow::Result;

#[link(name = "rnnoise")]
unsafe extern "C" {
    fn rnnoise_create(model: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    fn rnnoise_destroy(st: *mut std::ffi::c_void);
    fn rnnoise_get_frame_size() -> i32;
    fn rnnoise_process_frame(st: *mut std::ffi::c_void, out: *mut f32, input: *const f32) -> f32;
}

/// RNNoise expects 48 kHz frames. Input and output stay on the computer.
pub fn denoise_48k(samples: &[f32]) -> Result<Vec<f32>> {
    let frame = unsafe { rnnoise_get_frame_size() } as usize;
    if frame == 0 {
        anyhow::bail!("rnnoise frame size");
    }
    let state = unsafe { rnnoise_create(std::ptr::null_mut()) };
    if state.is_null() {
        anyhow::bail!("rnnoise create");
    }
    let mut out = vec![0.0f32; samples.len()];
    let mut i = 0;
    while i + frame <= samples.len() {
        let mut input = vec![0.0f32; frame];
        let mut frame_out = vec![0.0f32; frame];
        for (dst, src) in input.iter_mut().zip(&samples[i..i + frame]) {
            *dst = *src * 32768.0;
        }
        unsafe {
            rnnoise_process_frame(state, frame_out.as_mut_ptr(), input.as_ptr());
        }
        for (dst, src) in out[i..i + frame].iter_mut().zip(frame_out) {
            *dst = src / 32768.0;
        }
        i += frame;
    }
    unsafe { rnnoise_destroy(state) };
    Ok(out)
}
