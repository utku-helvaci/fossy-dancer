use fruity_dancer::FruityDancer;
use nih_plug::prelude::*;

/// Runs the plugin as a standalone app. With the JACK backend it follows JACK transport; see
/// `--help` for the audio/MIDI backend options.
fn main() {
    nih_export_standalone::<FruityDancer>();
}
