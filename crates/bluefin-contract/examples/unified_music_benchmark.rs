//! Synthetic, local-only benchmark. Execute once through the admitted Forge plan.
use bluefin_contract::unified_music::*;
use std::{hint::black_box, time::Instant};
fn main() {
    let mut observations = Vec::with_capacity(10_000);
    let titles = [
        "Northern Lights",
        "Échos de la nuit",
        "東京の夜",
        "Blue Afternoon",
        "Σιωπή",
        "Sábado",
    ];
    for i in 0..8000 {
        let observation = Observation {
            kind: Kind::Track,
            source: Source {
                provider: "personalLibrary".into(),
                account: "synthetic".into(),
                id: format!("track-{i}"),
            },
            title: if i == 0 {
                "a".repeat(1000)
            } else {
                format!("{} {}", titles[i % titles.len()], i)
            },
            artists: vec![format!("Ária {}", i % 200)],
            album: Some(format!("Album {}", i % 600)),
            identities: vec![Identity {
                namespace: Namespace::MusicbrainzRecording,
                id: uuid::Uuid::from_u128(i as u128 + 1).to_string(),
            }],
            isrc: None,
            duration_ms: Some(120_000 + (i as u64 % 180) * 1000),
            explicit: Some(i % 5 == 0),
            version: if i % 17 == 0 {
                Some("Live".into())
            } else {
                None
            },
            year: Some(1980 + (i % 47) as u16),
            genres: vec![if i % 2 == 0 {
                "Jazz".into()
            } else {
                "Electronic".into()
            }],
            available: true,
        };
        if i < 2000 {
            let mut copy = observation.clone();
            copy.source.provider = "appleMusic".into();
            copy.source.id = format!("catalog-{i}");
            observations.push(copy);
        }
        observations.push(observation);
    }
    let dataset_observations = observations.len();
    let start = Instant::now();
    let index = LibraryIndex::build(observations).expect("bounded synthetic dataset");
    let build_micros = start.elapsed().as_micros();
    let summary = index.summary();
    let repeated_query = "a".repeat(900);
    let queries = [
        "n",
        "no",
        "northern",
        "echo",
        "東京",
        "Σι",
        "aria 125",
        "genre:jazz year:1990..1999 -live",
        "explicit:false album:\"Album 15\"",
        "unmatched phrase",
        repeated_query.as_str(),
    ];
    let mut samples = Vec::with_capacity(1000);
    let mut checksum = 0usize;
    for i in 0..1100 {
        let request = SearchRequest {
            context: "synthetic".into(),
            revision: summary.revision.clone(),
            query: queries[i % queries.len()].into(),
            offset: 0,
            limit: 50,
            intent: None,
        };
        let start = Instant::now();
        let result = black_box(
            index
                .search(black_box(&request))
                .expect("valid synthetic query"),
        );
        let elapsed = start.elapsed().as_micros();
        checksum = checksum.wrapping_add(result.total);
        if i >= 100 {
            samples.push(elapsed);
        }
    }
    samples.sort_unstable();
    println!(
        "{}",
        serde_json::json!({"datasetObservations":dataset_observations,"entities":summary.total,
        "buildMicros":build_micros,"buildMs":build_micros as f64/1000.0,"warmupQueries":100,
        "searchSamples":samples.len(),"searchP50Micros":samples[samples.len()/2],
        "searchP95Micros":samples[samples.len()*95/100],"searchMaxMicros":samples.last(),
        "resultChecksum":checksum,"data":"synthetic; no provider or account records"})
    );
}
