//! The `devices` command: read-only enumeration of endpoints and their shared-mode periods.

use windows::Win32::Media::Audio::{IAudioClient, IAudioClient3, IMMDeviceEnumerator};

use crate::error::Result;
use crate::flow::Flow;
use crate::format::StreamFormat;
use crate::report::{format_frames, format_hns_as_ms, format_milliseconds, sub_10ms_verdict};
use crate::table::render_table;
use crate::units::frames_to_ms;
use crate::wasapi::{
    ComGuard, DevicePeriods, Endpoint, EnginePeriods, MixFormat, activate, create_enumerator,
    device_periods, engine_periods, list_endpoints, open_endpoint,
};

/// Everything learned about one endpoint; each part may have failed independently.
struct DeviceProbe {
    endpoint: Endpoint,
    mix_format: std::result::Result<StreamFormat, String>,
    periods: std::result::Result<DevicePeriods, String>,
    engine: std::result::Result<EnginePeriods, String>,
}

pub fn run() -> Result<()> {
    let _com = ComGuard::init_mta()?;
    let enumerator = create_enumerator()?;

    let mut probes = Vec::new();
    for flow in [Flow::Capture, Flow::Render] {
        let endpoints = list_endpoints(&enumerator, flow)?;
        println!(
            "=== Active {} endpoints: {} ===",
            flow.label(),
            endpoints.len()
        );
        for (index, endpoint) in endpoints.iter().enumerate() {
            let probe = probe_endpoint(&enumerator, endpoint);
            println!("{}", format_probe(index, &probe));
            probes.push(probe);
        }
    }

    println!("=== Summary ===");
    println!("{}", format_summary_table(&probes));
    Ok(())
}

fn probe_endpoint(enumerator: &IMMDeviceEnumerator, endpoint: &Endpoint) -> DeviceProbe {
    let failed = |reason: String| DeviceProbe {
        endpoint: endpoint.clone(),
        mix_format: Err(reason.clone()),
        periods: Err(reason.clone()),
        engine: Err(reason),
    };

    let device = match open_endpoint(enumerator, &endpoint.id) {
        Ok(device) => device,
        Err(error) => return failed(error.to_string()),
    };
    let client: IAudioClient = match activate(&device) {
        Ok(client) => client,
        Err(error) => return failed(format!("cannot activate IAudioClient: {error}")),
    };

    let mix = MixFormat::query(&client);
    let engine = match &mix {
        Ok(mix) => query_engine_periods(&device, mix),
        Err(error) => Err(error.to_string()),
    };
    DeviceProbe {
        endpoint: endpoint.clone(),
        mix_format: mix
            .as_ref()
            .map(MixFormat::describe)
            .map_err(ToString::to_string),
        periods: device_periods(&client).map_err(|error| error.to_string()),
        engine,
    }
}

fn query_engine_periods(
    device: &windows::Win32::Media::Audio::IMMDevice,
    mix: &MixFormat,
) -> std::result::Result<EnginePeriods, String> {
    let client3: IAudioClient3 =
        activate(device).map_err(|error| format!("IAudioClient3 unavailable ({error})"))?;
    engine_periods(&client3, mix.as_ptr()).map_err(|error| error.to_string())
}

fn format_probe(index: usize, probe: &DeviceProbe) -> String {
    let sample_rate = probe
        .mix_format
        .as_ref()
        .map_or(0, |format| format.sample_rate);
    let mut lines = vec![
        format!("[{index}] {}", probe.endpoint.name),
        format!("    id:            {}", probe.endpoint.id),
        format!(
            "    mix format:    {}",
            describe_result(&probe.mix_format, StreamFormat::describe)
        ),
        format!(
            "    device period: {}",
            describe_result(&probe.periods, |periods| format!(
                "default {}, minimum {}",
                format_hns_as_ms(periods.default_hns),
                format_hns_as_ms(periods.minimum_hns)
            ))
        ),
    ];
    match &probe.engine {
        Ok(engine) => {
            lines.push(format!(
                "    engine period: default {} | fundamental {} | minimum {} | maximum {}",
                format_frames(engine.default_frames, sample_rate),
                format_frames(engine.fundamental_frames, sample_rate),
                format_frames(engine.minimum_frames, sample_rate),
                format_frames(engine.maximum_frames, sample_rate),
            ));
            lines.push(format!(
                "    below 10 ms:   {}",
                sub_10ms_verdict(engine.minimum_frames, sample_rate)
            ));
        }
        Err(reason) => lines.push(format!("    engine period: not available ({reason})")),
    }
    lines.join("\n")
}

fn describe_result<T>(
    result: &std::result::Result<T, String>,
    describe: impl Fn(&T) -> String,
) -> String {
    match result {
        Ok(value) => describe(value),
        Err(reason) => format!("unavailable ({reason})"),
    }
}

fn format_summary_table(probes: &[DeviceProbe]) -> String {
    let headers = [
        "Flow",
        "Device",
        "Mix format",
        "Dev period def/min (ms)",
        "Engine def/fund/min/max (frames)",
        "Min engine (ms)",
        "<10 ms?",
    ];
    let rows: Vec<Vec<String>> = probes.iter().map(summary_row).collect();
    render_table(&headers, &rows)
}

fn summary_row(probe: &DeviceProbe) -> Vec<String> {
    let sample_rate = probe
        .mix_format
        .as_ref()
        .map_or(0, |format| format.sample_rate);
    let device_period = match &probe.periods {
        Ok(periods) => format!(
            "{:.3} / {:.3}",
            crate::units::hns_to_ms(periods.default_hns),
            crate::units::hns_to_ms(periods.minimum_hns)
        ),
        Err(_) => "n/a".to_owned(),
    };
    let (engine_frames, minimum_ms, below_10_ms) = match &probe.engine {
        Ok(engine) => {
            let minimum_ms = frames_to_ms(f64::from(engine.minimum_frames), sample_rate);
            (
                format!(
                    "{} / {} / {} / {}",
                    engine.default_frames,
                    engine.fundamental_frames,
                    engine.minimum_frames,
                    engine.maximum_frames
                ),
                format_milliseconds(minimum_ms),
                if minimum_ms < crate::report::DEFAULT_ENGINE_PERIOD_MS {
                    "yes"
                } else {
                    "no"
                }
                .to_owned(),
            )
        }
        Err(_) => ("n/a".to_owned(), "n/a".to_owned(), "n/a".to_owned()),
    };
    vec![
        probe.endpoint.flow.label().to_owned(),
        probe.endpoint.name.clone(),
        probe
            .mix_format
            .as_ref()
            .map_or_else(|_| "n/a".to_owned(), StreamFormat::describe),
        device_period,
        engine_frames,
        minimum_ms,
        below_10_ms,
    ]
}
