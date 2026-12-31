use std::cmp::Reverse;
use std::collections::hash_map::Entry;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use daw_core::event::{Event, EventKind, EventList, ParamId};
use daw_core::node::{Node, PortLayout, ProcessContext, TransportState};
use daw_core::time::SampleTime;

use crate::automation::{AutomationLane, RAMP_INTERVAL, next_grid};
use crate::delay::DelayLine;
use crate::graph::{EdgeEnd, EdgeKey, GraphDesc, LiveNode, LiveNodes, NodeId, NodeKey, NodeKind};
use crate::meter::NodeMeter;

/// Most audio channels one node may have on either side.
pub const MAX_CHANNELS: usize = 64;

/// Source of graph generations, unique across every engine in the process,
/// so a graph can never adopt nodes from another engine's graph.
static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

/// Parameter changes queued for one node between two cycles.
const PARAM_QUEUE: usize = 64;

/// Changes inside one block that every automation lane has room for in its
/// node's event list, on top of the value at the start of the block and of
/// [`EngineConfig::event_capacity`](crate::EngineConfig::event_capacity):
/// every ramp update inside the longest block, and three breakpoints. So
/// however many parameters of a node are automated, their ramps always
/// fit, whatever the block size. A lane with more breakpoints than that in
/// one block draws on what the event capacity has to spare, and loses
/// (counted) what does not fit.
fn lane_changes(max_frames: usize) -> usize {
    max_frames.div_ceil(RAMP_INTERVAL as usize) + 3
}

/// One automated parameter of a step.
struct Lane {
    param: ParamId,
    points: Arc<AutomationLane>,
    /// Changes sent so far in the block being processed.
    sent: usize,
}

fn param_event(param: ParamId, frame: usize, value: f64) -> Event {
    Event {
        frame: frame as u32,
        kind: EventKind::ParamValue { param, value },
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CompileError {
    #[error("an edge refers to node {0:?}, which is not in the graph")]
    UnknownNode(NodeId),
    #[error("node {node:?} has no audio output channel {channel}")]
    NoSuchOutput { node: NodeId, channel: u16 },
    #[error("node {node:?} has no audio input channel {channel}")]
    NoSuchInput { node: NodeId, channel: u16 },
    #[error("node {0:?} has no event output")]
    NoEventOutput(NodeId),
    #[error("node {0:?} has no event input")]
    NoEventInput(NodeId),
    #[error("the graph has a cycle through node {0:?}")]
    Cycle(NodeId),
    #[error("node {node:?} has {channels} channels; the limit is {MAX_CHANNELS}")]
    TooManyChannels { node: NodeId, channels: u16 },
    #[error("sample rate and block size must be positive")]
    InvalidConfig,
    #[error("two nodes have the key {0:?}")]
    DuplicateKey(NodeKey),
    #[error("the graph reuses nodes from a graph that is no longer the latest sent")]
    StaleGraph,
}

/// The most latency compile compensates on any path through the graph, in
/// seconds. Each early edge gets a delay line of up to this length, so a
/// plugin reporting a huge latency must not make compile allocate gigabytes.
/// Latency past the limit is clamped: the graph still plays, only that
/// path's compensation is off.
pub const MAX_LATENCY_SECONDS: f64 = 10.0;

/// One summing input of a step: a source channel, optionally through a
/// latency compensation delay.
struct Source {
    dst: usize,
    src_step: usize,
    src: usize,
    delay: Option<usize>,
}

/// Which external events a step gets.
#[derive(Default)]
enum External {
    #[default]
    None,
    /// Every source.
    All,
    /// These sources, by index.
    Sources(Vec<usize>),
}

impl External {
    fn of(routes: &[(NodeId, Option<usize>)], node: usize) -> Self {
        let mut sources = Vec::new();
        for &(id, source) in routes {
            if id.0 as usize != node {
                continue;
            }
            match source {
                None => return Self::All,
                Some(s) if !sources.contains(&s) => sources.push(s),
                Some(_) => {}
            }
        }
        if sources.is_empty() {
            Self::None
        } else {
            Self::Sources(sources)
        }
    }

    /// The lists of `external` this step reads. The last list holds the
    /// sources that have none of their own, so only `All` reads it.
    fn lists<'a>(&'a self, external: &'a [EventList]) -> impl Iterator<Item = &'a EventList> {
        let own = external.len().saturating_sub(1);
        let (all, some): (&[EventList], &[usize]) = match self {
            Self::None => (&[], &[]),
            Self::All => (external, &[]),
            Self::Sources(s) => (&[], s),
        };
        all.iter().chain(
            some.iter()
                .filter(move |&&i| i < own)
                .map(move |&i| &external[i]),
        )
    }
}

pub(crate) struct Step {
    id: NodeId,
    kind: NodeKind,
    name: String,
    key: Option<NodeKey>,
    ports: PortLayout,
    meter: Option<Arc<NodeMeter>>,
    automation: Vec<Lane>,
    /// Reset by [`CompiledGraph::silence`].
    tail: bool,
    node: Box<dyn Node>,
    n_in: usize,
    n_out: usize,
    /// `n_in` channels of `max_frames` samples each, back to back.
    inputs: Vec<f32>,
    outputs: Vec<f32>,
    sources: Vec<Source>,
    event_sources: Vec<usize>,
    external_events: External,
    events_in: EventList,
    events_out: EventList,
    params: EventList,
    latency: u32,
    /// How early the node wants to hear of notes: its [`Node::look_ahead`].
    look_ahead: u32,
    /// How early the node is to announce its notes: the largest look-ahead
    /// among the nodes its events go to.
    announce: u32,
    /// How late this step's audio input is: the largest latency of its
    /// sources. Automation is read this far back, so it lines up with the
    /// audio it shapes.
    in_latency: u32,
}

impl Step {
    /// This node as the end of a named edge, if it can be one.
    fn end(&self) -> Option<EdgeEnd> {
        match self.kind {
            NodeKind::Input => Some(EdgeEnd::Input),
            _ => self.key.map(EdgeEnd::Keyed),
        }
    }
}

/// A graph ready to run on the RT thread: nodes in process order, every
/// buffer and delay line preallocated.
pub struct CompiledGraph {
    steps: Vec<Step>,
    delays: Vec<DelayLine>,
    /// `NodeId` to step index.
    index: Vec<usize>,
    master: usize,
    max_frames: usize,
    sample_rate: f64,
    latency: u32,
    /// `(step in the previous graph, step here)` of every reused node.
    transfers: Vec<(usize, usize)>,
    /// `(delay line in the previous graph, delay line here)` of every edge
    /// that is delayed in both.
    delay_transfers: Vec<(usize, usize)>,
    /// Generation of the graph the transfers refer to.
    pub(crate) base: u64,
    pub(crate) generation: u64,
    /// This graph's keyed nodes, for building the next graph.
    pub(crate) live: Arc<LiveNodes>,
}

impl CompiledGraph {
    /// Checks a graph without consuming it, so a caller can keep its nodes
    /// when the graph is invalid.
    pub fn validate(desc: &GraphDesc) -> Result<(), CompileError> {
        let n = desc.nodes.len();
        let ports: Vec<_> = desc.nodes.iter().map(|e| e.node.ports()).collect();
        let check = |id: NodeId| {
            if (id.0 as usize) < n {
                Ok(id.0 as usize)
            } else {
                Err(CompileError::UnknownNode(id))
            }
        };
        for (i, p) in ports.iter().enumerate() {
            let channels = p.audio_in.max(p.audio_out);
            if channels as usize > MAX_CHANNELS {
                return Err(CompileError::TooManyChannels {
                    node: NodeId(i as u32),
                    channels,
                });
            }
        }
        for e in &desc.audio_edges {
            if e.from_channel >= ports[check(e.from)?].audio_out {
                return Err(CompileError::NoSuchOutput {
                    node: e.from,
                    channel: e.from_channel,
                });
            }
            if e.to_channel >= ports[check(e.to)?].audio_in {
                return Err(CompileError::NoSuchInput {
                    node: e.to,
                    channel: e.to_channel,
                });
            }
        }
        for e in &desc.event_edges {
            if !ports[check(e.from)?].event_out {
                return Err(CompileError::NoEventOutput(e.from));
            }
            if !ports[check(e.to)?].event_in {
                return Err(CompileError::NoEventInput(e.to));
            }
        }
        for &(id, _) in &desc.external_events {
            if !ports[check(id)?].event_in {
                return Err(CompileError::NoEventInput(id));
            }
        }
        let mut keys = HashSet::new();
        for (i, entry) in desc.nodes.iter().enumerate() {
            if let Some(k) = entry.key
                && !keys.insert(k)
            {
                return Err(CompileError::DuplicateKey(k));
            }
            if !entry.automation.is_empty() && !ports[i].event_in {
                return Err(CompileError::NoEventInput(NodeId(i as u32)));
            }
        }
        topo_order(desc).map(|_| ())
    }

    /// Validates `desc`, calls `prepare` on every node, sorts the nodes,
    /// allocates buffers and inserts latency compensation delays. A node may
    /// change its ports in `prepare`, so the graph is validated again after.
    ///
    /// Runs off the RT thread; it allocates freely.
    pub fn compile(
        mut desc: GraphDesc,
        sample_rate: f64,
        max_frames: u32,
        event_capacity: usize,
    ) -> Result<Self, CompileError> {
        if sample_rate.is_nan() || sample_rate <= 0.0 || max_frames == 0 {
            return Err(CompileError::InvalidConfig);
        }
        Self::validate(&desc)?;
        for entry in &mut desc.nodes {
            entry.node.prepare(sample_rate, max_frames);
        }
        Self::validate(&desc)?;
        let order = topo_order(&desc)?;
        let mf = max_frames as usize;

        let mut index = vec![0; desc.nodes.len()];
        for (step, &node) in order.iter().enumerate() {
            index[node] = step;
        }

        let GraphDesc {
            nodes,
            audio_edges,
            event_edges,
            external_events,
            master,
            live,
            ..
        } = desc;
        let mut transfers = Vec::new();
        let mut slots: Vec<Option<_>> = nodes.into_iter().map(Some).collect();
        let mut steps: Vec<Step> = order
            .iter()
            .map(|&i| {
                let entry = slots[i]
                    .take()
                    .expect("each node appears once in the order");
                let ports = entry.node.ports();
                let (n_in, n_out) = (ports.audio_in as usize, ports.audio_out as usize);
                if let Some(old) = entry.reuse {
                    transfers.push((old, index[i]));
                }
                let automation: Vec<Lane> = entry
                    .automation
                    .into_iter()
                    .map(|(param, points)| Lane {
                        param,
                        points,
                        sent: 0,
                    })
                    .collect();
                // Each lane's start value and changes; see `lane_changes`.
                let automation_room = automation.len() * (1 + lane_changes(mf));
                Step {
                    id: NodeId(i as u32),
                    kind: entry.kind,
                    name: entry.name,
                    key: entry.key,
                    ports: ports.clone(),
                    meter: entry.meter,
                    automation,
                    tail: entry.tail,
                    latency: entry.node.latency(),
                    look_ahead: entry.node.look_ahead(),
                    announce: 0,
                    node: entry.node,
                    n_in,
                    n_out,
                    inputs: vec![0.0; n_in * mf],
                    outputs: vec![0.0; n_out * mf],
                    sources: Vec::new(),
                    event_sources: Vec::new(),
                    external_events: External::of(&external_events, i),
                    // Automation needs an event input; `validate` checked.
                    events_in: EventList::with_capacity(if ports.event_in {
                        event_capacity + automation_room
                    } else {
                        0
                    }),
                    events_out: EventList::with_capacity(if ports.event_out {
                        event_capacity
                    } else {
                        0
                    }),
                    params: EventList::with_capacity(PARAM_QUEUE),
                    in_latency: 0,
                }
            })
            .collect();

        // Latency in topological order: a node's output is late by the
        // latest of its audio inputs plus its own latency. Every edge that
        // arrives early is delayed to match the latest one.
        let max_latency = (sample_rate * MAX_LATENCY_SECONDS).min(u32::MAX as f64) as u32;
        let mut out_latency = vec![0u32; steps.len()];
        let mut in_latency = vec![0u32; steps.len()];
        for s in 0..steps.len() {
            let latest = audio_edges
                .iter()
                .filter(|e| index[e.to.0 as usize] == s)
                .map(|e| out_latency[index[e.from.0 as usize]])
                .max()
                .unwrap_or(0);
            in_latency[s] = latest;
            steps[s].in_latency = latest;
            out_latency[s] = latest.saturating_add(steps[s].latency).min(max_latency);
        }

        // A delayed edge between keyed nodes (or from the input) is named,
        // so the next graph can take over the audio in its delay line. Of several
        // edges between the same two channels only the first is named.
        let mut delays = Vec::new();
        let mut delay_keys = HashMap::new();
        let mut delay_transfers = Vec::new();
        for e in &audio_edges {
            let (src_step, dst_step) = (index[e.from.0 as usize], index[e.to.0 as usize]);
            let lag = in_latency[dst_step] - out_latency[src_step];
            let delay = (lag > 0).then(|| {
                let line = delays.len();
                delays.push(DelayLine::new(lag as usize));
                if let (Some(from), Some(to)) = (steps[src_step].end(), steps[dst_step].end())
                    && let Entry::Vacant(slot) =
                        delay_keys.entry(((from, e.from_channel), (to, e.to_channel)))
                {
                    if let Some(&old) = live.delays.get(slot.key()) {
                        delay_transfers.push((old, line));
                    }
                    slot.insert(line);
                }
                line
            });
            steps[dst_step].sources.push(Source {
                dst: e.to_channel as usize * mf,
                src_step,
                src: e.from_channel as usize * mf,
                delay,
            });
        }
        for e in &event_edges {
            let (src, dst) = (index[e.from.0 as usize], index[e.to.0 as usize]);
            steps[dst].event_sources.push(src);
            steps[src].announce = steps[src].announce.max(steps[dst].look_ahead);
        }
        // A reused node hears this when it moves in, see `adopt`.
        for step in &mut steps {
            step.node.announce_ahead(step.announce);
        }

        let master = index[master.0 as usize];
        let generation = NEXT_GENERATION.fetch_add(1, Ordering::Relaxed);
        let live_nodes = Arc::new(live_nodes(&steps, delay_keys, generation));
        Ok(Self {
            latency: out_latency[master],
            steps,
            delays,
            index,
            master,
            max_frames: mf,
            sample_rate,
            transfers,
            delay_transfers,
            base: live.generation,
            generation,
            live: live_nodes,
        })
    }

    /// Moves every reused node out of `old` into this graph, leaving the
    /// placeholders behind, and takes over the audio in flight in the
    /// latency compensation of every edge both graphs delay. Swapping boxes
    /// neither allocates nor frees. Does nothing unless `old` is the graph
    /// this one was built against.
    pub(crate) fn adopt(&mut self, old: &mut CompiledGraph) {
        if old.generation != self.base {
            return;
        }
        for &(from, to) in &self.transfers {
            std::mem::swap(&mut self.steps[to].node, &mut old.steps[from].node);
            let step = &mut self.steps[to];
            step.node.announce_ahead(step.announce);
            // Parameter changes queued on the old graph since its last block
            // follow the node. Both lists have the same capacity.
            std::mem::swap(&mut self.steps[to].params, &mut old.steps[from].params);
        }
        for &(from, to) in &self.delay_transfers {
            self.delays[to].adopt(&mut old.delays[from]);
        }
    }

    /// Whether [`adopt`](Self::adopt) has nodes to take over.
    pub fn reuses_nodes(&self) -> bool {
        !self.transfers.is_empty()
    }

    /// Samples from the earliest input to the master output.
    pub fn latency(&self) -> u32 {
        self.latency
    }

    pub fn sample_rate(&self) -> f64 {
        self.sample_rate
    }

    pub fn max_frames(&self) -> u32 {
        self.max_frames as u32
    }

    /// Node ids in the order they are processed.
    pub fn order(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.steps.iter().map(|s| s.id)
    }

    /// Number of latency compensation delay lines inserted.
    pub fn delay_lines(&self) -> usize {
        self.delays.len()
    }

    pub fn output_channels(&self) -> usize {
        self.steps[self.master].n_out
    }

    /// Cuts off what is still sounding: resets every node marked with
    /// [`GraphDesc::set_tail`] and clears every delay line, so reverb and
    /// delay tails and held voices stop at once. Other nodes (players,
    /// strips) keep their state. RT-safe as long as the nodes' `reset` is.
    pub(crate) fn silence(&mut self) {
        for s in self.steps.iter_mut().filter(|s| s.tail) {
            s.node.reset();
        }
        for d in &mut self.delays {
            d.reset();
        }
    }

    /// Queues a parameter change for `node`, applied at the start of the next
    /// cycle. RT-safe. Returns `false` if the node is unknown, has no event
    /// input to deliver the change to, or its queue is full.
    pub(crate) fn queue_param(&mut self, node: NodeId, param: u32, value: f64) -> bool {
        let Some(&step) = self.index.get(node.0 as usize) else {
            return false;
        };
        let step = &mut self.steps[step];
        // The Input node is never processed, and a node without an event
        // input has no room in `events_in`, so the change would be lost.
        if step.kind == NodeKind::Input || !step.ports.event_in {
            return false;
        }
        step.params.push(param_event(param, 0, value)).is_ok()
    }

    /// The master's output for the last processed block.
    pub(crate) fn output(&self, channel: usize, frames: usize) -> &[f32] {
        let start = channel * self.max_frames;
        &self.steps[self.master].outputs[start..start + frames]
    }

    /// Runs every node once for `frames` samples (at most `max_frames`).
    /// `audio_in[ch][offset..offset + frames]` feeds the input node.
    /// Returns what did not fit a node's event list and was dropped.
    /// RT-safe.
    pub(crate) fn process(
        &mut self,
        transport: &TransportState,
        frames: usize,
        audio_in: &[&[f32]],
        offset: usize,
        external: &[EventList],
    ) -> Dropped {
        debug_assert!(frames <= self.max_frames);
        let mf = self.max_frames;
        let mut dropped = Dropped::default();
        let Self { steps, delays, .. } = self;
        for i in 0..steps.len() {
            let (done, rest) = steps.split_at_mut(i);
            let step = &mut rest[0];
            step.events_out.clear();

            if step.kind == NodeKind::Input {
                for (ch, out) in step.outputs.chunks_exact_mut(mf).enumerate() {
                    match audio_in
                        .get(ch)
                        .and_then(|c| c.get(offset..offset + frames))
                    {
                        Some(src) => out[..frames].copy_from_slice(src),
                        None => out[..frames].fill(0.0),
                    }
                    if let Some(meter) = &step.meter {
                        meter.update(ch, &out[..frames]);
                    }
                }
                continue;
            }

            for ch in step.inputs.chunks_exact_mut(mf) {
                ch[..frames].fill(0.0);
            }
            for s in &step.sources {
                let src = &done[s.src_step].outputs[s.src..s.src + frames];
                let dst = &mut step.inputs[s.dst..s.dst + frames];
                match s.delay {
                    Some(d) => delays[d].mix_into(src, dst),
                    None => {
                        for (d, x) in dst.iter_mut().zip(src) {
                            *d += *x;
                        }
                    }
                }
            }

            // Events that don't fit are dropped, since a full list must not
            // allocate; the list counts them, and each kind is read off it
            // once its events are in.
            step.events_in.clear();
            for e in step.params.iter() {
                let _ = step.events_in.push(*e);
            }
            step.params.clear();
            if transport.playing {
                // A dense ramp must not fill the list and crowd out the notes
                // added below (a lost note-off hangs the note), so leave room
                // for them.
                let mut reserve = 0;
                for list in step.external_events.lists(external) {
                    reserve += list.len();
                }
                for &src in &step.event_sources {
                    reserve += done[src].events_out.len();
                }
                // The audio in this step's input left the timeline
                // `in_latency` samples ago; before project start the lane
                // holds its first value.
                let now = transport.position.0 - i64::from(step.in_latency);
                dropped.params += emit_automation(
                    &mut step.automation,
                    now,
                    frames,
                    &mut step.events_in,
                    reserve,
                    lane_changes(mf),
                );
            }
            dropped.params += step.events_in.take_overflow();
            for list in step.external_events.lists(external) {
                for e in list.iter() {
                    let _ = step.events_in.push(*e);
                }
            }
            for &src in &step.event_sources {
                for e in done[src].events_out.iter() {
                    let _ = step.events_in.push(*e);
                }
            }
            dropped.events += step.events_in.take_overflow();

            let mut ins: [&[f32]; MAX_CHANNELS] = [&[]; MAX_CHANNELS];
            for (slot, ch) in ins.iter_mut().zip(step.inputs.chunks_exact(mf)) {
                *slot = &ch[..frames];
            }
            let mut outs: [&mut [f32]; MAX_CHANNELS] =
                std::array::from_fn(|_| <&mut [f32]>::default());
            for (slot, ch) in outs.iter_mut().zip(step.outputs.chunks_exact_mut(mf)) {
                let ch = &mut ch[..frames];
                ch.fill(0.0);
                *slot = ch;
            }
            let mut ctx = ProcessContext {
                frames: frames as u32,
                transport,
                audio_in: &ins[..step.n_in],
                audio_out: &mut outs[..step.n_out],
                events_in: &step.events_in,
                events_out: &mut step.events_out,
            };
            step.node.process(&mut ctx);
            // What the node had no room to send on: a clip's notes, a
            // plugin's MIDI output.
            dropped.events += step.events_out.take_overflow();
            if let Some(meter) = &step.meter {
                for (ch, out) in step.outputs.chunks_exact(mf).enumerate() {
                    meter.update(ch, &out[..frames]);
                }
            }
        }
        dropped
    }
}

/// What one block could not deliver because a node's event list was full.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Dropped {
    /// Parameter changes, queued or from automation.
    pub params: u64,
    /// Notes and other events: into a node from outside or from another
    /// node, and out of a node that made more than its output list holds.
    pub events: u64,
}

impl std::ops::AddAssign for Dropped {
    fn add_assign(&mut self, other: Self) {
        self.params += other.params;
        self.events += other.events;
    }
}

/// Pushes what `lanes` do in the block of `frames` samples starting at `now`.
/// `reserve` slots of `out` are left free for the notes still to come, as far
/// as that leaves every lane its own `own` changes. Returns how many changes
/// were held back for that; those `out` had no room for at all are in its
/// own [overflow count](EventList::take_overflow). RT-safe.
fn emit_automation(
    lanes: &mut [Lane],
    now: i64,
    frames: usize,
    out: &mut EventList,
    reserve: usize,
    own: usize,
) -> u64 {
    let mut held_back = 0;
    // Every lane's value at the start of the block goes first: whatever is
    // dropped below, no parameter is left behind for longer than a block.
    for lane in lanes.iter_mut() {
        lane.sent = 0;
        if let Some(value) = lane.points.value_at(SampleTime(now)) {
            let _ = out.push(param_event(lane.param, 0, value));
        }
    }
    // What the lanes may use between them beyond their own changes.
    let mut spare = out
        .capacity()
        .saturating_sub(reserve)
        .saturating_sub(out.len() + lanes.len() * own);
    // Then the changes inside the block, one stretch of the ramp grid at a
    // time, so that events are pushed (nearly) in time order: the list
    // keeps itself sorted, and appending is the cheap way to fill it.
    let end = now + frames as i64;
    let mut from = now;
    while from + 1 < end {
        // Up to and without the next grid time, which starts a stretch.
        let to = next_grid(from + 1).min(end);
        for lane in lanes.iter_mut() {
            for (t, value) in lane.points.changes(from, (to - from) as usize) {
                if lane.sent >= own && spare == 0 {
                    held_back += 1;
                    continue;
                }
                let event = param_event(lane.param, (t - now) as usize, value);
                if out.push(event).is_ok() {
                    if lane.sent >= own {
                        spare -= 1;
                    }
                    lane.sent += 1;
                }
            }
        }
        from = to - 1;
    }
    held_back
}

/// The keyed nodes of `steps` and the delay lines between them.
fn live_nodes(steps: &[Step], delays: HashMap<EdgeKey, usize>, generation: u64) -> LiveNodes {
    let nodes: HashMap<_, _> = steps
        .iter()
        .enumerate()
        .filter_map(|(step, s)| {
            let live = LiveNode {
                id: s.id,
                step,
                kind: s.kind,
                name: s.name.clone(),
                ports: s.ports.clone(),
                latency: s.latency,
                look_ahead: s.look_ahead,
                meter: s.meter.clone(),
            };
            Some((s.key?, live))
        })
        .collect();
    LiveNodes {
        generation,
        nodes,
        delays,
    }
}

/// Kahn's algorithm over audio and event edges. Ties go to the lowest
/// `NodeId`, so the order (and therefore summing order) is deterministic.
fn topo_order(desc: &GraphDesc) -> Result<Vec<usize>, CompileError> {
    let n = desc.nodes.len();
    let mut indegree = vec![0usize; n];
    let mut next: Vec<Vec<usize>> = vec![Vec::new(); n];
    let edges = desc
        .audio_edges
        .iter()
        .map(|e| (e.from, e.to))
        .chain(desc.event_edges.iter().map(|e| (e.from, e.to)));
    for (from, to) in edges {
        let (from, to) = (from.0 as usize, to.0 as usize);
        if from >= n || to >= n {
            return Err(CompileError::UnknownNode(NodeId(from.max(to) as u32)));
        }
        next[from].push(to);
        indegree[to] += 1;
    }
    let mut ready: BinaryHeap<Reverse<usize>> =
        (0..n).filter(|&i| indegree[i] == 0).map(Reverse).collect();
    let mut order = Vec::with_capacity(n);
    while let Some(Reverse(i)) = ready.pop() {
        order.push(i);
        for &j in &next[i] {
            indegree[j] -= 1;
            if indegree[j] == 0 {
                ready.push(Reverse(j));
            }
        }
    }
    if order.len() < n {
        let stuck = (0..n).find(|&i| indegree[i] > 0).unwrap_or(0);
        return Err(CompileError::Cycle(NodeId(stuck as u32)));
    }
    Ok(order)
}
