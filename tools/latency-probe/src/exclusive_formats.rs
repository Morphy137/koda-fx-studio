//! The `exclusive-formats` command: lists the sample formats a virtual cable render device
//! accepts in exclusive mode. It only calls `IsFormatSupported`; no stream is ever opened and
//! nothing is played.

use windows::Win32::Media::Audio::IAudioClient;

use crate::args::ExclusiveFormatsOptions;
use crate::error::Result;
use crate::exclusive::{
    ExclusiveRenderPermit, LISTING_CHANNELS, LISTING_SAMPLE_RATE, first_accepted,
    format_probe_lines,
};
use crate::exclusive_stream::probe_formats;
use crate::flow::Flow;
use crate::plan::select_endpoint;
use crate::report::format_hns_as_ms;
use crate::wasapi::{ComGuard, activate, create_enumerator, device_periods, open_endpoint};

pub fn run(options: &ExclusiveFormatsOptions) -> Result<()> {
    let _com = ComGuard::init_mta()?;
    let enumerator = create_enumerator()?;

    let endpoint = select_endpoint(&enumerator, Flow::Render, &options.render)?;
    // The CABLE-only guard runs before the device is even activated.
    let permit = ExclusiveRenderPermit::for_endpoint(&endpoint)?;

    let device = open_endpoint(&enumerator, &endpoint.id)?;
    let client: IAudioClient = activate(&device)?;
    let periods = device_periods(&client)?;
    let probes = probe_formats(&client, &permit, LISTING_SAMPLE_RATE, LISTING_CHANNELS)?;

    println!(
        "Exclusive-mode formats of \"{}\" (IsFormatSupported only; no stream is opened):",
        endpoint.name
    );
    for line in format_probe_lines(&probes, LISTING_SAMPLE_RATE, LISTING_CHANNELS) {
        println!("{line}");
    }
    match first_accepted(&probes) {
        Some(format) => println!(
            "preferred (first accepted): {}",
            format.describe(LISTING_SAMPLE_RATE, LISTING_CHANNELS)
        ),
        None => println!("preferred: none, the device accepted no candidate format"),
    }
    println!(
        "device period: default {} | minimum {}",
        format_hns_as_ms(periods.default_hns),
        format_hns_as_ms(periods.minimum_hns)
    );
    Ok(())
}
