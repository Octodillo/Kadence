//! A tiny split processor/controller VST3 used by this crate's tests.
//!
//! - Stereo in and out, multiplied by parameter 0 ("Gain", plain = normalized, 0..1). A
//!   `set_outputs` message with an int attribute `channels` (1 or 2) switches the output to
//!   mono or back; the host is expected to call `restartComponent(kIoChanged)` after it. With
//!   a nonzero int attribute `locked`, the plugin then refuses any other output arrangement.
//! - Parameter 1 ("Peak") is read only; the processor reports the output peak through it.
//! - Parameter 2 ("Activations") is read only; the processor reports how many times it has
//!   been activated through it, as the count / 100.
//! - Note events are echoed to the event output.
//! - Reports 32 samples of latency.
//! - Component state is the gain as a little-endian f64. The controller saves 8 bytes but
//!   answers kNotImplemented when asked to load them.
//! - MIDI CC 7 and CC 123 (all notes off) are mapped to the gain.
//! - After a `meter_on` message the processor sends its controller a `meter` message from
//!   every `process` call. The controller counts the messages it gets in (hidden) parameter
//!   4, and those that arrive on a thread other than the one that created it in parameter 3.
//! - A `quirks` message with an int attribute `bits` makes the component behave like plugins
//!   that leave calls out: see the `QUIRK_` constants.
//! - `testgain_module_counts` reports how often ModuleEntry and ModuleExit ran and whether
//!   two of those calls ever overlapped.

#![allow(non_snake_case, clippy::unnecessary_cast)]

use std::ffi::{c_char, c_void};
use std::slice;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use vst3::Steinberg::Vst::*;
use vst3::Steinberg::*;
use vst3::{Class, ComPtr, ComRef, ComWrapper, Interface, uid};

const NAME: &str = "Test Gain";
const LATENCY: u32 = 32;
const GAIN: ParamID = 0;
const PEAK: ParamID = 1;
const ACTIVATIONS: ParamID = 2;

fn copy_cstr(src: &str, dst: &mut [c_char]) {
    for (d, s) in dst.iter_mut().zip(src.bytes().chain(std::iter::once(0))) {
        *d = s as c_char;
    }
}

fn copy_wstr(src: &str, dst: &mut [TChar]) {
    for (d, s) in dst
        .iter_mut()
        .zip(src.encode_utf16().chain(std::iter::once(0)))
    {
        *d = s as TChar;
    }
}

unsafe fn read_f64(stream: *mut IBStream) -> Option<f64> {
    let stream = unsafe { ComRef::from_raw(stream) }?;
    let mut bytes = [0u8; 8];
    let mut n = 0;
    unsafe { stream.read(bytes.as_mut_ptr().cast(), 8, &mut n) };
    (n == 8).then(|| f64::from_le_bytes(bytes))
}

unsafe fn write_f64(stream: *mut IBStream, v: f64) -> tresult {
    let Some(stream) = (unsafe { ComRef::from_raw(stream) }) else {
        return kInvalidArgument;
    };
    let mut bytes = v.to_le_bytes();
    let mut n = 0;
    unsafe { stream.write(bytes.as_mut_ptr().cast(), 8, &mut n) };
    if n == 8 { kResultOk } else { kResultFalse }
}

struct Processor {
    gain: AtomicU64,
    activations: AtomicU32,
    /// Output channels, 1 or 2.
    outputs: AtomicI32,
    /// Refuse output arrangements other than `outputs`.
    locked: AtomicBool,
    peer: Mutex<Option<ComPtr<IConnectionPoint>>>,
    host: Mutex<Option<ComPtr<IHostApplication>>>,
    /// Send `meter` messages from `process`.
    meter: AtomicBool,
    /// `QUIRK_*` bits, from a `quirks` message.
    quirks: AtomicI32,
}

/// `setProcessing` answers kNotImplemented, as the SDK's base class does.
const QUIRK_NO_SET_PROCESSING: i32 = 1;
/// The component's `getState` answers kNotImplemented.
const QUIRK_NO_STATE: i32 = 2;

impl Class for Processor {
    type Interfaces = (IComponent, IAudioProcessor, IConnectionPoint);
}

impl Processor {
    const CID: TUID = uid(0x8E2A4C11, 0x5B3D4F60, 0x9A7E21C4, 0xD0F3B512);

    fn gain(&self) -> f64 {
        f64::from_bits(self.gain.load(Ordering::Relaxed))
    }

    fn has_quirk(&self, quirk: i32) -> bool {
        self.quirks.load(Ordering::Relaxed) & quirk != 0
    }

    /// Sends the controller a `meter` message, the way plugins report levels.
    fn send_meter(&self) {
        let host = self.host.lock().unwrap();
        let peer = self.peer.lock().unwrap();
        let (Some(host), Some(peer)) = (host.as_ref(), peer.as_ref()) else {
            return;
        };
        let mut cid: TUID = IMessage::IID.map(|b| b as c_char);
        let mut iid = cid;
        let mut obj: *mut c_void = std::ptr::null_mut();
        unsafe {
            if host.createInstance(&mut cid, &mut iid, &mut obj) != kResultOk {
                return;
            }
            let Some(message) = ComPtr::from_raw(obj as *mut IMessage) else {
                return;
            };
            message.setMessageID(c"meter".as_ptr());
            peer.notify(message.as_ptr());
        }
    }

    fn arrangement(&self, dir: BusDirection) -> SpeakerArrangement {
        if dir == BusDirections_::kOutput as BusDirection
            && self.outputs.load(Ordering::Relaxed) == 1
        {
            SpeakerArr::kMono
        } else {
            SpeakerArr::kStereo
        }
    }
}

impl IPluginBaseTrait for Processor {
    unsafe fn initialize(&self, context: *mut FUnknown) -> tresult {
        *self.host.lock().unwrap() =
            unsafe { ComRef::from_raw(context) }.and_then(|c| c.cast::<IHostApplication>());
        kResultOk
    }

    unsafe fn terminate(&self) -> tresult {
        kResultOk
    }
}

impl IConnectionPointTrait for Processor {
    unsafe fn connect(&self, other: *mut IConnectionPoint) -> tresult {
        *self.peer.lock().unwrap() = unsafe { ComRef::from_raw(other) }.map(|r| r.to_com_ptr());
        kResultOk
    }

    unsafe fn disconnect(&self, _other: *mut IConnectionPoint) -> tresult {
        *self.peer.lock().unwrap() = None;
        kResultOk
    }

    unsafe fn notify(&self, message: *mut IMessage) -> tresult {
        let Some(message) = (unsafe { ComRef::from_raw(message) }) else {
            return kInvalidArgument;
        };
        let id = unsafe { std::ffi::CStr::from_ptr(message.getMessageID()) };
        if id == c"meter_on" {
            self.meter.store(true, Ordering::Relaxed);
            return kResultOk;
        }
        let Some(attrs) = (unsafe { ComRef::from_raw(message.getAttributes()) }) else {
            return kInvalidArgument;
        };
        if id == c"quirks" {
            let mut bits = 0i64;
            unsafe { attrs.getInt(c"bits".as_ptr(), &mut bits) };
            self.quirks.store(bits as i32, Ordering::Relaxed);
            return kResultOk;
        }
        if id != c"set_outputs" {
            return kResultFalse;
        }
        let mut channels = 0i64;
        if unsafe { attrs.getInt(c"channels".as_ptr(), &mut channels) } != kResultOk
            || !(1..=2).contains(&channels)
        {
            return kInvalidArgument;
        }
        let mut locked = 0i64;
        unsafe { attrs.getInt(c"locked".as_ptr(), &mut locked) };
        self.outputs.store(channels as i32, Ordering::Relaxed);
        self.locked.store(locked != 0, Ordering::Relaxed);
        kResultOk
    }
}

impl IComponentTrait for Processor {
    unsafe fn getControllerClassId(&self, class_id: *mut TUID) -> tresult {
        unsafe { *class_id = Controller::CID };
        kResultOk
    }

    unsafe fn setIoMode(&self, _mode: IoMode) -> tresult {
        kResultOk
    }

    unsafe fn getBusCount(&self, _media: MediaType, _dir: BusDirection) -> i32 {
        1
    }

    unsafe fn getBusInfo(
        &self,
        media: MediaType,
        dir: BusDirection,
        index: i32,
        bus: *mut BusInfo,
    ) -> tresult {
        if index != 0 {
            return kInvalidArgument;
        }
        let bus = unsafe { &mut *bus };
        bus.mediaType = media;
        bus.direction = dir;
        bus.busType = BusTypes_::kMain as BusType;
        bus.flags = BusInfo_::BusFlags_::kDefaultActive as u32;
        if media == MediaTypes_::kAudio as MediaType {
            bus.channelCount = if dir == BusDirections_::kOutput as BusDirection {
                self.outputs.load(Ordering::Relaxed)
            } else {
                2
            };
            copy_wstr("Main", &mut bus.name);
        } else {
            bus.channelCount = 16;
            copy_wstr("Notes", &mut bus.name);
        }
        kResultOk
    }

    unsafe fn getRoutingInfo(&self, _in: *mut RoutingInfo, _out: *mut RoutingInfo) -> tresult {
        kNotImplemented
    }

    unsafe fn activateBus(&self, _m: MediaType, _d: BusDirection, _i: i32, _s: TBool) -> tresult {
        kResultOk
    }

    unsafe fn setActive(&self, state: TBool) -> tresult {
        if state != 0 {
            self.activations.fetch_add(1, Ordering::Relaxed);
        }
        kResultOk
    }

    unsafe fn setState(&self, state: *mut IBStream) -> tresult {
        match unsafe { read_f64(state) } {
            Some(g) => {
                self.gain.store(g.to_bits(), Ordering::Relaxed);
                kResultOk
            }
            None => kResultFalse,
        }
    }

    unsafe fn getState(&self, state: *mut IBStream) -> tresult {
        if self.has_quirk(QUIRK_NO_STATE) {
            return kNotImplemented;
        }
        unsafe { write_f64(state, self.gain()) }
    }
}

impl IAudioProcessorTrait for Processor {
    unsafe fn setBusArrangements(
        &self,
        inputs: *mut SpeakerArrangement,
        num_ins: i32,
        outputs: *mut SpeakerArrangement,
        num_outs: i32,
    ) -> tresult {
        if num_ins != 1 || num_outs != 1 || unsafe { *inputs } != SpeakerArr::kStereo {
            return kResultFalse;
        }
        let channels = match unsafe { *outputs } {
            SpeakerArr::kMono => 1,
            SpeakerArr::kStereo => 2,
            _ => return kResultFalse,
        };
        if self.locked.load(Ordering::Relaxed) && channels != self.outputs.load(Ordering::Relaxed) {
            return kResultFalse;
        }
        self.outputs.store(channels, Ordering::Relaxed);
        kResultTrue
    }

    unsafe fn getBusArrangement(
        &self,
        dir: BusDirection,
        index: i32,
        arr: *mut SpeakerArrangement,
    ) -> tresult {
        if index != 0 {
            return kInvalidArgument;
        }
        unsafe { *arr = self.arrangement(dir) };
        kResultOk
    }

    unsafe fn canProcessSampleSize(&self, size: i32) -> tresult {
        if size == SymbolicSampleSizes_::kSample32 as i32 {
            kResultOk
        } else {
            kNotImplemented
        }
    }

    unsafe fn getLatencySamples(&self) -> u32 {
        LATENCY
    }

    unsafe fn setupProcessing(&self, _setup: *mut ProcessSetup) -> tresult {
        kResultOk
    }

    unsafe fn setProcessing(&self, _state: TBool) -> tresult {
        if self.has_quirk(QUIRK_NO_SET_PROCESSING) {
            kNotImplemented
        } else {
            kResultOk
        }
    }

    unsafe fn process(&self, data: *mut ProcessData) -> tresult {
        let data = unsafe { &*data };

        if let Some(changes) = unsafe { ComRef::from_raw(data.inputParameterChanges) } {
            for i in 0..unsafe { changes.getParameterCount() } {
                let Some(q) = (unsafe { ComRef::from_raw(changes.getParameterData(i)) }) else {
                    continue;
                };
                if unsafe { q.getParameterId() } != GAIN {
                    continue;
                }
                let (mut offset, mut value) = (0, 0.0);
                let last = unsafe { q.getPointCount() } - 1;
                if unsafe { q.getPoint(last, &mut offset, &mut value) } == kResultTrue {
                    self.gain.store(value.to_bits(), Ordering::Relaxed);
                }
            }
        }

        if let (Some(input), Some(output)) = unsafe {
            (
                ComRef::from_raw(data.inputEvents),
                ComRef::from_raw(data.outputEvents),
            )
        } {
            for i in 0..unsafe { input.getEventCount() } {
                let mut e: Event = unsafe { std::mem::zeroed() };
                if unsafe { input.getEvent(i, &mut e) } == kResultOk {
                    unsafe { output.addEvent(&mut e) };
                }
            }
        }

        if self.meter.load(Ordering::Relaxed) {
            self.send_meter();
        }

        let gain = self.gain() as f32;
        let n = data.numSamples as usize;
        let mut peak = 0.0f32;
        if data.numInputs == 1 && data.numOutputs == 1 {
            unsafe {
                let ins = slice::from_raw_parts(data.inputs, 1)[0];
                let outs = slice::from_raw_parts(data.outputs, 1)[0];
                let ins =
                    slice::from_raw_parts(ins.__field0.channelBuffers32, ins.numChannels as usize);
                let outs = slice::from_raw_parts(
                    outs.__field0.channelBuffers32,
                    outs.numChannels as usize,
                );
                for (i, o) in ins.iter().zip(outs) {
                    let i = slice::from_raw_parts(*i, n);
                    let o = slice::from_raw_parts_mut(*o, n);
                    for (x, y) in i.iter().zip(o.iter_mut()) {
                        *y = x * gain;
                        peak = peak.max(y.abs());
                    }
                }
            }
        }

        if let Some(out) = unsafe { ComRef::from_raw(data.outputParameterChanges) } {
            let mut index = 0;
            if let Some(q) = unsafe { ComRef::from_raw(out.addParameterData(&PEAK, &mut index)) } {
                unsafe { q.addPoint(0, peak.min(1.0) as f64, &mut index) };
            }
            let activations = self.activations.load(Ordering::Relaxed) as f64 / 100.0;
            if let Some(q) =
                unsafe { ComRef::from_raw(out.addParameterData(&ACTIVATIONS, &mut index)) }
            {
                unsafe { q.addPoint(0, activations.min(1.0), &mut index) };
            }
        }
        kResultOk
    }

    unsafe fn getTailSamples(&self) -> u32 {
        0
    }
}

/// Parameters 3 and 4 are not listed; they count `meter` messages (see the top).
const METER_OFF_THREAD: usize = 3;
const METER_TOTAL: usize = 4;

struct Controller {
    values: Mutex<[f64; 5]>,
    thread: std::thread::ThreadId,
    handler: Mutex<Option<ComPtr<IComponentHandler>>>,
}

impl Class for Controller {
    type Interfaces = (IEditController, IMidiMapping, IConnectionPoint);
}

impl Controller {
    const CID: TUID = uid(0x4F61D2A7, 0x1C8B4E39, 0xB25A6E0D, 0x7C94F3A8);
}

impl IPluginBaseTrait for Controller {
    unsafe fn initialize(&self, _context: *mut FUnknown) -> tresult {
        kResultOk
    }

    unsafe fn terminate(&self) -> tresult {
        kResultOk
    }
}

impl IConnectionPointTrait for Controller {
    unsafe fn connect(&self, _other: *mut IConnectionPoint) -> tresult {
        kResultOk
    }

    unsafe fn disconnect(&self, _other: *mut IConnectionPoint) -> tresult {
        kResultOk
    }

    unsafe fn notify(&self, message: *mut IMessage) -> tresult {
        let Some(message) = (unsafe { ComRef::from_raw(message) }) else {
            return kInvalidArgument;
        };
        if unsafe { std::ffi::CStr::from_ptr(message.getMessageID()) } != c"meter" {
            return kResultFalse;
        }
        let mut values = self.values.lock().unwrap();
        values[METER_TOTAL] += 1.0;
        if std::thread::current().id() != self.thread {
            values[METER_OFF_THREAD] += 1.0;
        }
        kResultOk
    }
}

impl IMidiMappingTrait for Controller {
    unsafe fn getMidiControllerAssignment(
        &self,
        bus: i32,
        _channel: i16,
        cc: CtrlNumber,
        id: *mut ParamID,
    ) -> tresult {
        const ALL_NOTES_OFF: CtrlNumber = 123;
        let mapped = [ControllerNumbers_::kCtrlVolume as CtrlNumber, ALL_NOTES_OFF];
        if bus == 0 && mapped.contains(&cc) {
            unsafe { *id = GAIN };
            kResultTrue
        } else {
            kResultFalse
        }
    }
}

impl IEditControllerTrait for Controller {
    unsafe fn setComponentState(&self, state: *mut IBStream) -> tresult {
        match unsafe { read_f64(state) } {
            Some(g) => {
                self.values.lock().unwrap()[GAIN as usize] = g;
                kResultOk
            }
            None => kResultFalse,
        }
    }

    // Like JUCE-built plugins, the controller saves something but refuses to load it; the
    // host must still treat the restore as a success.
    unsafe fn setState(&self, _state: *mut IBStream) -> tresult {
        kNotImplemented
    }

    unsafe fn getState(&self, state: *mut IBStream) -> tresult {
        unsafe { write_f64(state, 0.0) }
    }

    unsafe fn getParameterCount(&self) -> i32 {
        3
    }

    unsafe fn getParameterInfo(&self, index: i32, info: *mut ParameterInfo) -> tresult {
        let info = unsafe { &mut *info };
        let (title, flags) = match index as u32 {
            GAIN => ("Gain", ParameterInfo_::ParameterFlags_::kCanAutomate),
            PEAK => ("Peak", ParameterInfo_::ParameterFlags_::kIsReadOnly),
            ACTIVATIONS => ("Activations", ParameterInfo_::ParameterFlags_::kIsReadOnly),
            _ => return kInvalidArgument,
        };
        info.id = index as ParamID;
        copy_wstr(title, &mut info.title);
        copy_wstr(title, &mut info.shortTitle);
        copy_wstr("", &mut info.units);
        info.stepCount = 0;
        info.defaultNormalizedValue = if index == 0 { 1.0 } else { 0.0 };
        info.unitId = 0;
        info.flags = flags as i32;
        kResultOk
    }

    unsafe fn getParamStringByValue(
        &self,
        _id: ParamID,
        _v: ParamValue,
        _s: *mut String128,
    ) -> tresult {
        kNotImplemented
    }

    unsafe fn getParamValueByString(
        &self,
        _id: ParamID,
        _s: *mut TChar,
        _v: *mut ParamValue,
    ) -> tresult {
        kNotImplemented
    }

    unsafe fn normalizedParamToPlain(&self, _id: ParamID, v: ParamValue) -> ParamValue {
        v
    }

    unsafe fn plainParamToNormalized(&self, _id: ParamID, v: ParamValue) -> ParamValue {
        v
    }

    unsafe fn getParamNormalized(&self, id: ParamID) -> ParamValue {
        self.values
            .lock()
            .unwrap()
            .get(id as usize)
            .copied()
            .unwrap_or(0.0)
    }

    unsafe fn setParamNormalized(&self, id: ParamID, v: ParamValue) -> tresult {
        match self.values.lock().unwrap().get_mut(id as usize) {
            Some(slot) => {
                *slot = v;
                kResultOk
            }
            None => kInvalidArgument,
        }
    }

    unsafe fn setComponentHandler(&self, handler: *mut IComponentHandler) -> tresult {
        *self.handler.lock().unwrap() =
            unsafe { ComRef::from_raw(handler) }.map(|r| r.to_com_ptr());
        kResultOk
    }

    unsafe fn createView(&self, _name: FIDString) -> *mut IPlugView {
        std::ptr::null_mut()
    }
}

struct Factory;

impl Class for Factory {
    type Interfaces = (IPluginFactory2,);
}

impl IPluginFactoryTrait for Factory {
    unsafe fn getFactoryInfo(&self, info: *mut PFactoryInfo) -> tresult {
        let info = unsafe { &mut *info };
        copy_cstr("Kadence Tests", &mut info.vendor);
        copy_cstr("", &mut info.url);
        copy_cstr("", &mut info.email);
        info.flags = PFactoryInfo_::FactoryFlags_::kUnicode as int32;
        kResultOk
    }

    unsafe fn countClasses(&self) -> i32 {
        2
    }

    unsafe fn getClassInfo(&self, index: i32, info: *mut PClassInfo) -> tresult {
        let info = unsafe { &mut *info };
        let (cid, category) = match index {
            0 => (Processor::CID, "Audio Module Class"),
            1 => (Controller::CID, "Component Controller Class"),
            _ => return kInvalidArgument,
        };
        info.cid = cid;
        info.cardinality = PClassInfo_::ClassCardinality_::kManyInstances as int32;
        copy_cstr(category, &mut info.category);
        copy_cstr(NAME, &mut info.name);
        kResultOk
    }

    unsafe fn createInstance(
        &self,
        cid: FIDString,
        iid: FIDString,
        obj: *mut *mut c_void,
    ) -> tresult {
        let instance = match unsafe { *(cid as *const TUID) } {
            Processor::CID => ComWrapper::new(Processor {
                gain: AtomicU64::new(1.0f64.to_bits()),
                activations: AtomicU32::new(0),
                outputs: AtomicI32::new(2),
                locked: AtomicBool::new(false),
                peer: Mutex::new(None),
                host: Mutex::new(None),
                meter: AtomicBool::new(false),
                quirks: AtomicI32::new(0),
            })
            .to_com_ptr::<FUnknown>(),
            Controller::CID => ComWrapper::new(Controller {
                values: Mutex::new([1.0, 0.0, 0.0, 0.0, 0.0]),
                thread: std::thread::current().id(),
                handler: Mutex::new(None),
            })
            .to_com_ptr::<FUnknown>(),
            _ => None,
        };
        match instance {
            Some(instance) => unsafe {
                let ptr = instance.as_ptr();
                ((*(*ptr).vtbl).queryInterface)(ptr, iid as *const TUID, obj)
            },
            None => kInvalidArgument,
        }
    }
}

impl IPluginFactory2Trait for Factory {
    unsafe fn getClassInfo2(&self, index: i32, info: *mut PClassInfo2) -> tresult {
        let mut base: PClassInfo = unsafe { std::mem::zeroed() };
        let result = unsafe { self.getClassInfo(index, &mut base) };
        if result != kResultOk {
            return result;
        }
        let info = unsafe { &mut *info };
        info.cid = base.cid;
        info.cardinality = base.cardinality;
        info.category = base.category;
        info.name = base.name;
        info.classFlags = 0;
        copy_cstr("Fx", &mut info.subCategories);
        copy_cstr("Kadence Tests", &mut info.vendor);
        copy_cstr("1.0.0", &mut info.version);
        copy_cstr("VST 3.8.0", &mut info.sdkVersion);
        kResultOk
    }
}

static MODULE_ENTRIES: AtomicU32 = AtomicU32::new(0);
static MODULE_EXITS: AtomicU32 = AtomicU32::new(0);
static MODULE_OVERLAPS: AtomicU32 = AtomicU32::new(0);
static IN_MODULE_CALL: AtomicBool = AtomicBool::new(false);

/// Counts one ModuleEntry or ModuleExit. The SDK's versions update a plain counter and a
/// global factory, so the host must never run two at once; take long enough to notice.
fn module_call(counter: &AtomicU32) {
    if IN_MODULE_CALL.swap(true, Ordering::AcqRel) {
        MODULE_OVERLAPS.fetch_add(1, Ordering::Relaxed);
    }
    std::thread::sleep(Duration::from_millis(2));
    counter.fetch_add(1, Ordering::Relaxed);
    IN_MODULE_CALL.store(false, Ordering::Release);
}

#[unsafe(no_mangle)]
extern "system" fn ModuleEntry(_handle: *mut c_void) -> bool {
    module_call(&MODULE_ENTRIES);
    true
}

#[unsafe(no_mangle)]
extern "system" fn ModuleExit() -> bool {
    module_call(&MODULE_EXITS);
    true
}

/// Writes entries, exits and overlapping calls so far to `out[0..3]`.
///
/// # Safety
/// `out` must point at three writable `u32`s.
#[unsafe(no_mangle)]
unsafe extern "C" fn testgain_module_counts(out: *mut u32) {
    let counts =
        [&MODULE_ENTRIES, &MODULE_EXITS, &MODULE_OVERLAPS].map(|c| c.load(Ordering::Relaxed));
    unsafe { std::ptr::copy_nonoverlapping(counts.as_ptr(), out, 3) };
}

#[unsafe(no_mangle)]
extern "system" fn GetPluginFactory() -> *mut IPluginFactory {
    ComWrapper::new(Factory)
        .to_com_ptr::<IPluginFactory>()
        .map_or(std::ptr::null_mut(), |p| p.into_raw())
}
