//! The Amstrad ROMs (copyright Amstrad; distribution permitted, see
//! roms/README.copyright). The Pentagon uses the 128K ROMs.

use crate::Model;

static ROM_48: &[u8] = include_bytes!("../../../roms/48.rom");
static ROM_128_0: &[u8] = include_bytes!("../../../roms/128-0.rom");
static ROM_128_1: &[u8] = include_bytes!("../../../roms/128-1.rom");
static ROM_PLUS2_0: &[u8] = include_bytes!("../../../roms/plus2-0.rom");
static ROM_PLUS2_1: &[u8] = include_bytes!("../../../roms/plus2-1.rom");
static ROM_PLUS3_0: &[u8] = include_bytes!("../../../roms/plus3-0.rom");
static ROM_PLUS3_1: &[u8] = include_bytes!("../../../roms/plus3-1.rom");
static ROM_PLUS3_2: &[u8] = include_bytes!("../../../roms/plus3-2.rom");
static ROM_PLUS3_3: &[u8] = include_bytes!("../../../roms/plus3-3.rom");
static ROM_TC2048: &[u8] = include_bytes!("../../../roms/tc2048.rom");

pub(crate) fn for_model(model: Model) -> Vec<&'static [u8]> {
    match model {
        Model::Spectrum16k | Model::Spectrum48k => vec![ROM_48],
        Model::TimexTc2048 => vec![ROM_TC2048],
        Model::Spectrum128k | Model::Pentagon128 => vec![ROM_128_0, ROM_128_1],
        Model::SpectrumPlus2 => vec![ROM_PLUS2_0, ROM_PLUS2_1],
        Model::SpectrumPlus2A | Model::SpectrumPlus3 => {
            vec![ROM_PLUS3_0, ROM_PLUS3_1, ROM_PLUS3_2, ROM_PLUS3_3]
        }
    }
}

/// Total ROM size of a model.
pub(crate) fn size_for_model(model: Model) -> usize {
    for_model(model).iter().map(|r| r.len()).sum()
}
