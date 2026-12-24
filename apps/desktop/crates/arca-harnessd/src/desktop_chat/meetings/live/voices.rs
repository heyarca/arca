//! A moving local voice estimate for the last few completed captions.
//! No recording file, transcript text, contact or voice vector crosses the pipe.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::collections::{BTreeMap, BTreeSet};
use tokio::io::AsyncWriteExt;

// The helper sees at most two minutes and 40 turns per channel. Only the
// helper retains running centers, scoped to this capture, in memory.
const WINDOW_MS: u64 = 120_000;
type Range = [u64; 2];

#[derive(Default)]
pub(super) struct Labels {
    by_time: BTreeMap<(&'static str, Range), usize>,
    next: usize,
    issued: [BTreeSet<usize>; 2],
    split: [Vec<(usize, Vec<Range>)>; 2],
}

impl Labels {
    pub(super) fn get(&self, channel: &'static str, range: Range) -> Option<usize> {
        self.by_time.get(&(channel, range)).copied()
    }

    pub(super) fn retain(&mut self, lines: &[Line]) {
        self.by_time.retain(|(channel, range), _| {
            let first = lines.partition_point(|line| [line.start_ms, line.end_ms] < *range);
            lines[first..]
                .iter()
                .take_while(|line| [line.start_ms, line.end_ms] == *range)
                .any(|line| line.channel == *channel)
        });
    }

    // Cluster IDs change on every pass. Match the old turns in both
    // directions. A one-to-many tie must not steal a displayed label.
    pub(super) fn update(
        &mut self,
        channel: &'static str,
        ranges: &[Range],
        ids: &[Option<String>],
    ) {
        if ranges.len() != ids.len() || ranges.len() > STATUS_LINES {
            return;
        }
        let track = index_of(channel);
        let mut groups = BTreeMap::<&str, Vec<Range>>::new();
        let mut votes = BTreeMap::<usize, usize>::new();
        for (&range, id) in ranges.iter().zip(ids) {
            let Some(id) = id.as_deref().filter(|id| !id.is_empty()) else {
                continue;
            };
            groups.entry(id).or_default().push(range);
            if let Some(old) = self.get(channel, range) {
                *votes.entry(old).or_default() += 1;
            }
        }
        let mut ordered = groups.into_iter().collect::<Vec<_>>();
        ordered.sort_by_key(|(_, group)| group[0]);
        let previous = std::mem::take(&mut self.split[track]);
        let mut used = BTreeSet::new();
        let mut new = Vec::new();
        for (id, group) in ordered {
            let mut prior = BTreeMap::<usize, usize>::new();
            let mut fresh = Vec::new();
            for range in group {
                if let Some(number) = self.get(channel, range) {
                    *prior.entry(number).or_default() += 1;
                } else {
                    fresh.push(range);
                }
            }
            if let Some((&n, &count)) = prior.iter().max_by_key(|(_, count)| **count) {
                if count * 2 > prior.values().sum::<usize>() && count * 2 > votes[&n] {
                    used.insert(n);
                    for range in fresh {
                        self.by_time.insert((channel, range), n);
                    }
                } else if prior.len() == 1 && fresh.len() >= 2 {
                    // A recurring minority split gets a new label only after
                    // two matching windows. Never renumber past captions.
                    let agreed = previous.iter().any(|(old, rows)| {
                        *old == n && fresh.iter().filter(|range| rows.contains(range)).count() >= 2
                    });
                    if agreed {
                        new.push((id, fresh.clone(), Some(n)));
                    }
                    self.split[track].push((n, fresh));
                }
            } else if fresh.len() >= 2 {
                new.push((id, fresh, None));
            }
        }
        for (id, group, split_from) in new {
            if split_from.is_some_and(|n| !used.contains(&n)) {
                continue;
            }
            let number = if let Some(returning) = id.strip_prefix("return:") {
                let Ok(n) = returning.parse() else { continue };
                if !self.issued[track].contains(&n) || used.contains(&n) {
                    continue;
                }
                n
            } else {
                self.next += 1;
                if self.issued[track].len() < 32 {
                    self.issued[track].insert(self.next);
                }
                self.next
            };
            used.insert(number);
            for range in group {
                self.by_time.insert((channel, range), number);
            }
        }
    }
}

/// Owned by this recording. Closing or replacing the live state drops
/// the child and its pipes. Never wait on saved-meeting analysis here.
#[derive(Default)]
pub(super) struct Worker {
    cached: Option<Helper>,
    active: Option<tokio::task::AbortHandle>,
    pending: [bool; 2],
    warned: bool,
}

impl Drop for Worker {
    fn drop(&mut self) {
        if let Some(task) = self.active.take() {
            task.abort();
        }
    }
}

struct Helper {
    child: tokio::process::Child,
    output: tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStdout>>,
}

impl Helper {
    async fn query(
        slot: &mut Option<Self>,
        binary: &FsPath,
        models: &FsPath,
        request: &[u8],
    ) -> Option<Vec<Option<String>>> {
        use std::process::Stdio;
        use tokio::io::AsyncBufReadExt;
        if slot.is_none() {
            let mut child = tokio::process::Command::new(binary)
                .arg(models)
                .arg("--live")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()
                .ok()?;
            let output = tokio::io::BufReader::new(child.stdout.take()?).lines();
            *slot = Some(Self { child, output });
        }
        let worker = slot.as_mut()?;
        worker.child.stdin.as_mut()?.write_all(request).await.ok()?;
        let reply = worker.output.next_line().await.ok()??;
        serde_json::from_str(&reply).ok()
    }
}

pub(super) fn refresh(
    s: &MeetingsApp,
    id: Uuid,
    changed: [bool; 2],
) -> Option<tokio::task::JoinHandle<()>> {
    let (binary, models) = speakers::resources(s)?;
    let mut state = s.live.state.lock().ok()?;
    if state.id != Some(id) {
        return None;
    }
    let worker = &mut state.speaker;
    for (pending, new) in worker.pending.iter_mut().zip(changed) {
        *pending |= new;
    }
    if worker.active.is_some() {
        return None;
    }
    let mut cached = worker.cached.take();
    let s = s.clone();
    let task = tokio::spawn(async move {
        loop {
            let changed = {
                let Ok(mut state) = s.live.state.lock() else {
                    return;
                };
                if state.id != Some(id) {
                    return;
                }
                let worker = &mut state.speaker;
                if !worker.pending.contains(&true) {
                    worker.cached = cached;
                    worker.active = None;
                    return;
                }
                std::mem::take(&mut worker.pending)
            };
            let Some(session) = session_dir(&s, id) else {
                continue;
            };
            for (channel, files) in tracks(&session) {
                if !changed[index_of(channel)] {
                    continue;
                }
                let mut ranges = Vec::new();
                let mut numbers = Vec::new();
                s.live.edit(|state| {
                    if state.id != Some(id) {
                        return;
                    }
                    let Some(last) = state
                        .recent()
                        .iter()
                        .rev()
                        .find(|row| row.channel == channel)
                    else {
                        return;
                    };
                    let start = last.end_ms.saturating_sub(WINDOW_MS);
                    ranges = state
                        .recent()
                        .iter()
                        .filter(|row| row.channel == channel && row.start_ms >= start)
                        .map(|row| [row.start_ms, row.end_ms])
                        .collect();
                    numbers = ranges
                        .iter()
                        .map(|&r| state.voices.get(channel, r))
                        .collect();
                });
                if ranges.len() < 2 {
                    continue;
                }
                let from = ranges[0][0];
                let to = ranges[ranges.len() - 1][1];
                if to <= from || to - from > WINDOW_MS {
                    continue;
                }
                let turns = ranges
                    .iter()
                    .map(|[a, b]| [a - from, b - from])
                    .collect::<Vec<_>>();
                let request = tokio::task::spawn_blocking(move || {
                    let pcm = RecordingPcm::on_timeline(files)
                        .ok()?
                        .read_for_recognition(from * SAMPLES_PER_MS, (to - from) * SAMPLES_PER_MS)
                        .ok()?;
                    let bytes = pcm
                        .into_iter()
                        .flat_map(i16::to_le_bytes)
                        .collect::<Vec<_>>();
                    let mut data =
                        serde_json::to_vec(&json!({"turns":turns, "track":index_of(channel), "offset":from, "numbers":numbers, "pcm":STANDARD.encode(bytes)}))
                            .ok()?;
                    data.push(b'\n');
                    Some(data)
                })
                .await;
                let Ok(Some(request)) = request else { continue };
                let job = Helper::query(&mut cached, &binary, &models, &request);
                let response = tokio::time::timeout(Duration::from_secs(8), job).await;
                s.live.edit(|state| {
                    if state.id != Some(id) {
                        return;
                    }
                    if let Ok(Some(ids)) = response
                        && ids.len() == ranges.len()
                    {
                        state.voices.update(channel, &ranges, &ids);
                        state.voices.retain(&state.lines);
                    } else {
                        cached = None;
                        if !state.speaker.warned {
                            eprintln!("Live speaker estimates temporarily unavailable");
                            state.speaker.warned = true;
                        }
                    }
                });
            }
        }
    });
    // Register before releasing the state lock, even if the task finished
    // its first query immediately or stop races with this refresh.
    worker.active = Some(task.abort_handle());
    Some(task)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_matching_time_on_the_other_channel_does_not_keep_an_expired_voice() {
        let mut labels = Labels::default();
        let turns = [[0, 1000], [1000, 2000]];
        for channel in ["mic", "system"] {
            labels.update(channel, &turns, &[Some("a".into()), Some("a".into())]);
        }
        let line = |channel, [start_ms, end_ms]: Range| Line {
            channel,
            start_ms,
            end_ms,
            text: "yes".into(),
        };
        labels.retain(&[
            line("system", turns[0]),
            line("mic", turns[1]),
            line("system", turns[1]),
        ]);
        assert_eq!(labels.get("mic", turns[0]), None);
        assert_eq!(labels.get("system", turns[0]), Some(2));
        assert_eq!(labels.get("mic", turns[1]), Some(1));
        assert_eq!(labels.get("system", turns[1]), Some(2));
    }

    #[tokio::test]
    async fn finishing_exposes_only_numbered_final_ranges_and_cancels_the_helper() {
        let shared = Shared::default();
        let id = Uuid::new_v4();
        shared.begin(id);
        let line = |start_ms| Line {
            channel: "mic",
            start_ms,
            end_ms: start_ms + 1000,
            text: "private".into(),
        };
        shared.publish(
            id,
            vec![line(0), line(1000), line(2000)],
            vec![line(3000)],
            true,
            false,
        );
        let task = tokio::spawn(std::future::pending::<()>());
        shared.edit(|state| {
            state.voices.update(
                "mic",
                &[[0, 1000], [1000, 2000]],
                &[Some("a".into()), Some("a".into())],
            );
            state.speaker.active = Some(task.abort_handle());
        });
        assert!(shared.finish(Uuid::new_v4()).is_empty());
        assert!(shared.snapshot(id).is_some());
        let labels = shared.finish(id);
        assert_eq!(labels.len(), 2);
        assert_eq!(
            (
                labels[1].channel,
                labels[1].start_ms,
                labels[1].end_ms,
                labels[1].number
            ),
            ("mic", 1000, 2000, 1)
        );
        assert!(shared.finish(id).is_empty());
        assert!(shared.snapshot(id).is_none());
        assert!(
            tokio::time::timeout(Duration::from_secs(1), task)
                .await
                .unwrap()
                .unwrap_err()
                .is_cancelled()
        );
    }

    #[tokio::test]
    async fn two_batches_use_one_worker_without_waiting_for_a_saved_meeting() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path().join("state");
        fs::create_dir(&state).unwrap();
        let s = super::super::super::tests::service_with(
            &state,
            share::Share::new(Arc::new(share::Offline)),
        );
        let sessions = OwnerSessions::open(&state, "desktop").unwrap();
        let id = Uuid::new_v4();
        let session = sessions.create(&id.to_string()).unwrap();
        let mut pcm = super::super::tests::caf_header();
        pcm.resize(68 + 32000 * 4, 1);
        fs::write(session.path().join("microphone.caf"), pcm).unwrap();
        let folder = tmp.path().join("speaker-diarizer");
        let models = folder.join("models");
        for name in ["Segmentation", "FBank", "Embedding", "PldaRho"] {
            let model = models.join(format!("{name}.mlmodelc"));
            fs::create_dir_all(&model).unwrap();
            fs::write(model.join("coremldata.bin"), []).unwrap();
        }
        fs::write(models.join("plda-parameters.json"), b"{}").unwrap();
        let binary = folder.join("arca-speaker-diarizer");
        fs::write(
            &binary,
            r#"#!/bin/sh
echo started >> "$1/count"
while read -r message; do
  case "$message" in *private*) exit 3;; esac
  echo '["a","a"]'
done
"#,
        )
        .unwrap();
        fs::set_permissions(binary, fs::Permissions::from_mode(0o700)).unwrap();
        let _saving = s.speaker_worker.lock().await;
        s.live.begin(id);
        s.live.publish(
            id,
            vec![0, 1600]
                .into_iter()
                .map(|start_ms| Line {
                    start_ms,
                    end_ms: start_ms + 1300,
                    channel: "mic",
                    text: "private".into(),
                })
                .collect(),
            vec![],
            true,
            false,
        );
        for _ in 0..2 {
            refresh(&s, id, [true, false]).unwrap().await.unwrap();
            assert_eq!(s.live.snapshot(id).unwrap()["lines"][0]["speakerNumber"], 1);
        }
        assert_eq!(
            fs::read_to_string(models.join("count")).unwrap(),
            "started\n"
        );
        s.live.clear(id);
        assert!(s.live.snapshot(id).is_none());
    }

    #[test]
    fn same_window_is_stable_when_the_local_helper_renumbers_its_clusters() {
        let mut labels = Labels::default();
        let ranges: Vec<_> = (0..8).map(|i| [i * 2000, i * 2000 + 1500]).collect();
        let ids = |values: &[&str]| {
            values
                .iter()
                .map(|s| (!s.is_empty()).then(|| s.to_string()))
                .collect::<Vec<_>>()
        };
        labels.update("mic", &ranges[..4], &ids(&["a", "b", "a", "b"]));
        assert_eq!(labels.get("mic", ranges[0]), Some(1));
        assert_eq!(labels.get("mic", ranges[1]), Some(2));
        labels.update("mic", &ranges[2..], &ids(&["b", "a", "b", "a", "", "b"]));
        assert_eq!(labels.get("mic", ranges[4]), Some(1));
        assert_eq!(labels.get("mic", ranges[5]), Some(2));
        assert_eq!(labels.get("mic", ranges[6]), None);
        labels.update("system", &ranges[..4], &ids(&["a", "a", "a", "a"]));
        assert_eq!(labels.get("system", ranges[0]), Some(3));
        assert_eq!(labels.get("mic", ranges[0]), Some(1));
    }

    #[test]
    fn merged_or_split_votes_cannot_steal_an_existing_label() {
        let mut labels = Labels::default();
        let ranges: Vec<_> = (0..8).map(|i| [i * 2000, i * 2000 + 1500]).collect();
        let ids = |values: &[&str]| {
            values
                .iter()
                .map(|s| Some(s.to_string()))
                .collect::<Vec<_>>()
        };
        labels.update("mic", &ranges[..4], &ids(&["a", "a", "b", "b"]));
        labels.update(
            "mic",
            &ranges,
            &ids(&["a", "a", "a", "a", "a", "a", "a", "a"]),
        );
        assert_eq!(labels.get("mic", ranges[2]), Some(2));
        assert_eq!(labels.get("mic", ranges[5]), None);
        labels.update(
            "mic",
            &ranges,
            &ids(&["a", "c", "b", "b", "a", "c", "a", "c"]),
        );
        assert_eq!(labels.get("mic", ranges[5]), None);
        assert_eq!(labels.get("mic", ranges[4]), None);
    }

    #[test]
    fn a_split_needs_a_strong_majority_and_repeated_new_evidence() {
        let ranges: Vec<_> = (0..10).map(|i| [i * 2000, i * 2000 + 1500]).collect();
        let mut labels = Labels::default();
        let ids = |s: &str| s.chars().map(|c| Some(c.to_string())).collect::<Vec<_>>();
        labels.update("mic", &ranges[..4], &ids("aaaa"));
        labels.update("mic", &ranges[..7], &ids("aaababb"));
        // Do not relabel earlier turns or infer a guest on a single update.
        assert_eq!(labels.get("mic", ranges[3]), Some(1));
        assert_eq!(labels.get("mic", ranges[4]), Some(1));
        assert_eq!(labels.get("mic", ranges[5]), None);
        labels.update("mic", &ranges[..8], &ids("xxxyxyyx"));
        assert_eq!(labels.get("mic", ranges[4]), Some(1));
        assert_eq!(labels.get("mic", ranges[5]), Some(2));
        assert_eq!(labels.get("mic", ranges[6]), Some(2));
        assert_eq!(labels.get("mic", ranges[7]), Some(1));
        labels.update("mic", &ranges, &ids("xxxyxyyxyx"));
        assert_eq!(labels.get("mic", ranges[8]), Some(2));
        assert_eq!(labels.get("mic", ranges[9]), Some(1));
    }

    #[test]
    fn a_returning_guest_can_only_reuse_an_ordinal_from_the_current_track() {
        let mut labels = Labels::default();
        let labels_for = |s: &str| [Some(s.to_owned()), Some(s.to_owned())];
        let first = [[0, 3000], [4000, 8000]];
        let later = [[181000, 183000], [185000, 188000]];
        labels.update("mic", &first, &labels_for("a"));
        labels.update("system", &first, &labels_for("b"));
        labels.update("mic", &later, &labels_for("return:1"));
        assert_eq!(labels.get("mic", later[0]), Some(1));
        labels.update("system", &later, &labels_for("return:1"));
        assert_ne!(labels.get("system", later[0]), Some(1));
        labels.update(
            "mic",
            &[[200000, 202000], [203000, 205000]],
            &labels_for("return:500"),
        );
        assert_ne!(labels.get("mic", [200000, 202000]), Some(500));
    }

    #[test]
    fn an_uncorroborated_cluster_cannot_add_a_new_speaker() {
        let mut labels = Labels::default();
        labels.update("mic", &[[0, 2300]], &[Some("z".into())]);
        assert!(labels.get("mic", [0, 2300]).is_none());
    }
}
