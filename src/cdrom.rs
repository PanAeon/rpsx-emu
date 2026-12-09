use log::{error, info};

use serde::{Deserialize, Serialize};

mod cdtime;
mod result;
mod audio;
mod control;
mod fifo;
mod macros;
mod read;
mod response;
mod seek;
mod status;
mod xaadpcm;

use crate::cdrom::audio::PlayState;
use crate::cdrom::cdtime::CdTime;
use crate::cdrom::control::DriveMode;
use crate::cdrom::fifo::{DataFifo, ParameterFifo};
use crate::cdrom::read::ReadState;
use crate::cdrom::result::CdRomResult;
use crate::cdrom::xaadpcm::XaAdpcmState;
use crate::irq::InterruptController;
#[allow(clippy::wildcard_imports)]
use macros::*;
// use proc_macros::SaveState;
use std::{array, cmp};
use proc_bitfield::bits;



use crate::cd_cache::CdCache;
use crate::gpu::VideoStandard;
// use crate::cdxa::{self, AdpcmHistory, HighResResampler, LowResResampler, decode_audio_sector};
use crate::iso9660;
use crate::system::{Addressable};

pub const SECTOR_SIZE: u64 = 0x930;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrackType {
    Audio,
    Mode2352,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Track {
    pub id: u8,
    pub pregap_sector: u64,
    pub start_sector: u64,
    pub end_sector: u64,
    pub filename: String,
    pub len: u64,
    pub mode: TrackType,
}

impl Track {
    pub fn effective_start_time(&self) -> CdTime {
        CdTime::from_frames(self.start_sector as u32)
    }
}

#[derive(Serialize, Deserialize)]
pub struct Image {
    read_head: u64,
    // #[serde(skip)]
    // pub data: Box<[u8]>,
    pub tracks: Vec<Track>,
    // #[serde(skip)]
    // pub file: Option<File>,
    #[serde(skip)]
    pub cache: Option<CdCache>,
    pub serial: Option<String>,
}
#[allow(dead_code)]
impl Image {
    pub fn new(path: String) -> Self {
        // let path = f.unwrap();
        // let path = "/foo/psx/Spyro the Dragon (USA).bin";
        // let path = "/foo/psx/Silent Hill (USA).bin";
        // let path = "/foo/psx/celeste-collection.bin";
        // let path = "/foo/psx/CTR - Crash Team Racing (USA).bin";
        // let path = "/foo/psx/Crash Bandicoot (USA).bin";
        // let path = "/foo/psx/Metal Gear Solid (USA) (Disc 1).bin";
        // let path = "/foo/psx/Earthworm Jim 2 (Europe) (Track 01).bin";
        // let path = "/foo/psx/Mortal Kombat Trilogy (USA) (v1.1) (Track 01).bin";
        // let path = "/foo/psx/Final Fantasy VII (USA) (Disc 1).bin";
        // let path = "/foo/psx/Mega Man X4 (USA).bin";
        // let file = match File::open(path) {
        //     Ok(f) => f,
        //     Err(_) => panic!("can't read file")
        // };
        let (tracks, mut cache) = if path.ends_with(".bin") {
            let f = std::fs::File::open(&path).expect("ok");
            let len = f.metadata().expect("ok").len();
            let tracks = vec![Track {
                id: 1,
                filename: path.to_string(),
                len,
                pregap_sector: 0,
                start_sector: 2 * 75,
                end_sector: len / SECTOR_SIZE,
                mode: TrackType::Mode2352
            }];

            (tracks.clone(), CdCache::new(tracks))
        } else if path.ends_with(".cue") {
            let cue_tracks = crate::cue::parse_cue(&path);
            let tracks = crate::cue::load_cue(cue_tracks);
            (tracks.clone(), CdCache::new(tracks))
        } else {
            error!("don't know how to read : {}", path);
            std::process::exit(1);
        };
        // let mut data: Vec<u8> = vec![0u8; 2 * 75 * SECTOR_SIZE];
        // let mut data: Vec<u8> = vec![];
        // match file.read_to_end(&mut data) {
        //     Ok(_) => {},
        //     Err(_) => panic!("file read error")
        // };
        // file.read_to_end(&mut data);

        // Okay
        //
        // let mut iso = iso9660::open_image(&mut cache);

        // iso.entries.iter().for_each(|e| {
        //     println!(">>>>>> {} {}", String::from_utf8(e.name().to_vec()).expect("ok"), e.is_dir());
        // });

        // iso.ls();

        // println!(".....");
        let serial = extract_serial_number(&mut cache);

        if let Some(serial) = serial {
            println!("region: {:?}", serial.region());
        }

        let serial = serial.map(|x| String::from_utf8(x.0.to_vec()).expect("ok"));

        if let Some(serial) = &serial {
            println!("serial number: {}", serial);
        }

        // std::process::exit(0);

        //
        //
        Self {
            read_head: 0,
            // file: Some(file),
            cache: Some(cache),
            // data: data.into_boxed_slice(),
            tracks,
            serial,
        }
    }


    // pub fn seek(&mut self, sectors: u64) {
    //     self.read_head = sectors;
    // }
    // pub fn seek_location(&mut self, mins: u8, secs: u8, sect: u8) {
    //     let sectors = ((mins as usize) * 75 * 60) + ((secs as usize) * 75) + (sect as usize);
    //     self.read_head = sectors * SECTOR_SIZE;
    // }

    // pub fn read_sector_raw_at(&mut self, lba: u64) -> Option<Vec<u8>> {
    //     self.cache
    //         .as_mut()
    //         .unwrap()
    //         .read_sector(lba)
    //         .map(|x| x.to_vec())
    // }
    // pub fn advance_sector(&mut self) -> Option<Vec<u8>> {
    //     let start = self.read_head;
    //     self.read_head += 1;
    //     self.cache
    //         .as_mut()
    //         .unwrap()
    //         .read_sector(start)
    //         .map(|x| x.to_vec())
    //     // self.data[start..self.read_head].to_vec()
    // }

    pub fn find_track_by_time(&self, time: CdTime) -> Option<Track> {
        let absolute_time = time.to_frames() as u64;
        let current_track = self
            .tracks
            .partition_point(|t| t.pregap_sector <= absolute_time)
            .saturating_sub(1);
        // TODO: check if we are out of bounds
        Some(self.tracks[current_track].clone())
    }

    pub fn first_track_id(&self) -> u8 {
        self.tracks.first().expect("first track").id
    }
    pub fn last_track_id(&self) -> u8 {
        self.tracks.last().expect("last track").id
    }

    // pub fn track_mm_ss_ff(&self, track_id: u8) -> (u8, u8, u8) {
    //     let track = &self.tracks[track_id as usize - 1];
    //
    //     let start = if track.indexes[0].id == 1 {
    //         track.indexes[0].lba
    //     } else {
    //         track.indexes[1].lba
    //     };
    //     self.mm_ss_ff(start)
    // }

    pub fn last_track_end(&self) -> (u8, u8, u8) {
        let last_track = self.tracks.last().unwrap();
        // let track_idx = last_track.indexes.iter().find(|x| x.id != 0).unwrap();
        // let length = last_track.len + track_idx.lba;
        // let length = last_track.len + track_idx.lba;
        // let length = self.file.as_ref().unwrap().metadata().unwrap().len();
        mm_ss_ff(last_track.end_sector)
        // self.mm_ss_ff(self.data.len())
    }

    // INT3(amm,ass,asect,mode,file,channel,sm,ci)
    // pub fn get_current_sector_info(&mut self) -> [u8; 8] {
    //     // let (amm, ass, asect) = self.mm_ss_ff(self.read_head);
    //
    //     let sector = self.current_sector().expect("ok");
    //
    //     let amm = sector[0xC];
    //     let ass = sector[0xD];
    //     let asect = sector[0xE];
    //     let sector_mode = sector[0xF];
    //     let file = sector[0x10];
    //     let channel = sector[0x11];
    //     let submode = sector[0x12];
    //     let ci = sector[0x13];
    //     // let is_realtime_audio = (submode & 0x44) == 0x44;
    //     [amm, ass, asect, sector_mode, file, channel, submode, ci]
    // }

    pub fn current_track(&self) -> Track {
        let current_track = self
            .tracks
            .partition_point(|t| t.pregap_sector <= self.read_head)
            .saturating_sub(1);
        self.tracks[current_track].clone()
    }

    pub fn current_position_info(&self) -> [u8; 8] {
        let sector = self.read_head;
        let current_track = self
            .tracks
            .partition_point(|t| t.pregap_sector <= self.read_head)
            .saturating_sub(1);

        let current_track = &self.tracks[current_track];

        let in_pregap = sector <= current_track.start_sector;

        let current_index = if in_pregap { 0 } else { 1 };
        // let current_index = if current_track.indexes[0].id == 1 {
        //     0
        // } else {
        //     1
        // };

        // let current_index = current_track
        //     .indexes
        //     .partition_point(|i| i.lba <= self.read_head)
        //     .saturating_sub(1);

        // let track_index = &current_track.indexes[current_index];

        // let track_pos = (0, 0, 59);
        let track_pos = mm_ss_ff(
            self.read_head
                // .saturating_sub(2 * 75 * SECTOR_SIZE)
                .saturating_sub(current_track.start_sector),
        );
        let disk_pos = mm_ss_ff(self.read_head);

        info!("getlocp: sector: {} ", self.read_head);
        info!(
            "getlocp: {} {} {} {} {} {} {} {}",
            current_track.id,
            current_index,
            track_pos.0,
            track_pos.1,
            track_pos.2,
            disk_pos.0,
            disk_pos.1,
            disk_pos.2
        );

        [
            to_bcd(current_track.id).unwrap(),
            // to_bcd(0).unwrap(),
            to_bcd(current_index as u8).unwrap(),
            to_bcd(track_pos.0).unwrap(),
            to_bcd(track_pos.1).unwrap(),
            to_bcd(track_pos.2).unwrap(),
            to_bcd(disk_pos.0).unwrap(),
            to_bcd(disk_pos.1).unwrap(),
            to_bcd(disk_pos.2).unwrap(),
        ]
    }

    fn get_track_by_number(&self, track_num: u8) -> Option<&Track> {
        if track_num == 0 {
            self.tracks.last()
        } else {
            self.tracks.iter().find(|x| x.id == track_num)
        }
    }

    fn is_at_end_of_a_track(&self) -> bool {
        let sector = self.read_head;
        let current_track = self
            .tracks
            .partition_point(|t| t.pregap_sector <= self.read_head)
            .saturating_sub(1);

        let current_track = &self.tracks[current_track];

        sector >= current_track.end_sector - 1 //2 * 75
    }
    fn is_at_valid_location(&self) -> bool {
        let track = self.tracks.iter().find(|x| x.end_sector >= self.read_head);
        track.is_some()
    }

    fn read_sector(&mut self, time: CdTime, buffer: &mut [u8]) -> CdRomResult<()>{
        let lba = time.to_frames() as u64;
        // println!("lba: {}", lba);
        let sector = self.cache
            .as_mut()
            .unwrap()
            .read_sector(lba).expect("ok");

        buffer.copy_from_slice(&sector);
        Ok(())
    }

    fn track(&self, num: i32) -> Track {
        self.get_track_by_number(num as u8).unwrap().clone()
    }

    fn last_track(&self) -> Track {
        self.tracks.last().unwrap().clone()
    }
}


// Roughly 23,796 CPU cycles
const RECEIVE_COMMAND_CYCLES_STOPPED: u32 = 31;

// Roughly 50,401 CPU cycles
const RECEIVE_COMMAND_CYCLES_RUNNING: u32 = 65;

// Roughly 81,102 CPU cycles
const INIT_COMMAND_CYCLES: u32 = 105;

// Roughly half a second
// TODO is this too fast?
const SPIN_UP_CYCLES: u32 = 22_050;




#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct CdInterruptRegisters {
    enabled: u8,
    flags: u8,
    prev_pending: bool,
}

impl CdInterruptRegisters {
    fn new() -> Self {
        Self { enabled: 0, flags: 0, prev_pending: false }
    }

    // Used for the CD-ROM IRQ bit in I_STAT
    fn pending(self) -> bool {
        self.enabled & self.flags != 0
    }

    // Used to determine whether an interrupt is currently "queued"
    // Spyro 3 depends on interrupts "queueing" when flags are set even if the interrupts are not enabled
    fn int_queued(self) -> bool {
        self.flags & 7 != 0
    }

    fn read_enabled(self) -> u8 {
        // Bits 5-7 apparently always read as 1?
        let enabled = 0xE0 | self.enabled;
        log::debug!("Interrupts enabled read: {enabled:02X}");
        enabled
    }

    fn read_flags(self) -> u8 {
        // Bits 5-7 apparently always read as 1?
        let flags = 0xE0 | self.flags;
        log::trace!("Interrupt flags read: {flags:02X}");
        flags
    }

    fn write_enabled(&mut self, value: u8) {
        self.enabled = value & 0x1F;
        if !self.pending() {
            // Necessary to prevent a freeze if another interrupt is generated on the next clock
            // cycle
            self.prev_pending = false;
        }

        log::debug!("Interrupts enabled write: {:02X}", self.enabled);
    }

    fn write_flags(&mut self, value: u8, parameter_fifo: &mut ParameterFifo) {
        // Bits 0-4 acknowledge interrupts if set
        self.flags &= !(value & 0x1F);
        if !self.pending() {
            // Necessary to prevent a freeze if another interrupt is generated on the next clock
            // cycle
            self.prev_pending = false;
        }

        log::debug!("Acknowledged CD-ROM interrupts: {:02X}", value & 0x1F);

        // Bit 6 resets the parameter FIFO if set
        if bits!(value, 6) {
            parameter_fifo.reset();
            log::debug!("  Reset parameter FIFO");
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Command {
    Demute,
    GetId,
    GetLocL,
    GetLocP,
    GetStat,
    GetTD,
    GetTN,
    Init,
    MotorOn,
    Mute,
    Pause,
    Play,
    ReadN,
    ReadS,
    ReadToc,
    SeekL,
    SeekP,
    SetFilter,
    SetLoc,
    SetMode,
    Stop,
    Test,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default)]
enum CommandState {
    #[default]
    Idle,
    CommandQueued {
        command: Command,
        cycles: u32,
    },
    ReceivingCommand {
        command: Command,
        cycles_remaining: u32,
    },
    GeneratingSecondResponse {
        command: Command,
        cycles_remaining: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum SeekNextState {
    Pause,
    Read,
    Play,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum SpinUpNextState {
    Pause,
    Seek(CdTime, SeekNextState),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
enum DriveState {
    #[default]
    Stopped,
    SpinningUp {
        cycles_remaining: u32,
        next: SpinUpNextState,
    },
    Seeking {
        destination: CdTime,
        cycles_remaining: u32,
        next: SeekNextState,
    },
    PreparingToRead {
        time: CdTime,
        cycles_remaining: u32,
    },
    Reading(ReadState),
    PreparingToPlay {
        time: CdTime,
        cycles_remaining: u32,
    },
    Playing(PlayState),
    Paused {
        time: CdTime,
        int2_queued: bool,
    },
}

impl DriveState {
    fn current_time(self) -> CdTime {
        match self {
            Self::Stopped | Self::SpinningUp { .. } => CdTime::ZERO,
            Self::Paused { time, .. }
            | Self::PreparingToRead { time, .. }
            | Self::Reading(ReadState { time, .. })
            | Self::PreparingToPlay { time, .. }
            | Self::Playing(PlayState { time, .. })
            | Self::Seeking { destination: time, .. } => time,
        }
    }

    fn is_stopped_or_spinning_up(self) -> bool {
        matches!(self, Self::Stopped | Self::SpinningUp { .. })
    }
}

// Data: 16 header bytes + 2048 data bytes + 288 error detection/correction bytes
// Audio: 1176 signed 16-bit PCM samples, half for the left channel and half for the right channel
pub const BYTES_PER_SECTOR: usize = 2352;
// const BYTES_PER_SECTOR: usize = 2352;

type SectorBuffer = [u8; BYTES_PER_SECTOR];

#[derive(Serialize, Deserialize)]
pub struct CDRom {
    index: u8,
    pub disc: Option<Image>,
    interrupts: CdInterruptRegisters,
    parameter_fifo: ParameterFifo,
    response_fifo: ParameterFifo,
    data_fifo: DataFifo,

    #[serde(with = "serde_bytes")]
    sector_buffer: SectorBuffer,
    command_state: CommandState,
    drive_state: DriveState,
    drive_mode: DriveMode,
    seek_location: Option<CdTime>,
    scex_read: bool,
    audio_muted: bool,
    shell_opened: bool,
    pub current_audio_sample: (i16, i16),
    cd_to_spu_volume: [[u8; 2]; 2],
    next_cd_to_spu_volume: [[u8; 2]; 2],
    xa_adpcm: XaAdpcmState,
}

impl CDRom {
    pub fn new(disc: Option<Image>) -> Self {
        // Pretend the SCEx region code was always read if there's a disc in the drive
        let scex_read = disc.is_some();

        Self {
            index: 0,
            disc,
            interrupts: CdInterruptRegisters::new(),
            parameter_fifo: ParameterFifo::new(),
            response_fifo: ParameterFifo::new(),
            data_fifo: DataFifo::new(),
            sector_buffer: array::from_fn(|_| 0),
            command_state: CommandState::default(),
            drive_state: DriveState::default(),
            drive_mode: DriveMode::new(),
            seek_location: None,
            scex_read,
            audio_muted: false,
            shell_opened: false,
            current_audio_sample: (0, 0),
            cd_to_spu_volume: [[0; 2]; 2],
            next_cd_to_spu_volume: [[0; 2]; 2],
            xa_adpcm: XaAdpcmState::new(),
        }
    }

    pub fn get_region(&mut self) -> Region {
        let region = if let Some(disk) = self.disc.as_mut() {
            let serial = extract_serial_number(disk.cache.as_mut().unwrap());
            if let Some(serial) = serial {
                serial.region()
            } else {
                None
            }
        } else {
            None
        };
        region.unwrap_or(Region::NorthAmerica)
    }
    // pub fn from_state(state: CdControllerState, disc: Option<Image>) -> Self {
    //     Self {
    //         index: state.index,
    //         disc,
    //         interrupts: state.interrupts,
    //         parameter_fifo: state.parameter_fifo,
    //         response_fifo: state.response_fifo,
    //         data_fifo: state.data_fifo,
    //         sector_buffer: state.sector_buffer,
    //         command_state: state.command_state,
    //         drive_state: state.drive_state,
    //         drive_mode: state.drive_mode,
    //         seek_location: state.seek_location,
    //         scex_read: state.scex_read,
    //         audio_muted: state.audio_muted,
    //         shell_opened: state.shell_opened,
    //         current_audio_sample: state.current_audio_sample,
    //         cd_to_spu_volume: state.cd_to_spu_volume,
    //         next_cd_to_spu_volume: state.next_cd_to_spu_volume,
    //         xa_adpcm: state.xa_adpcm,
    //     }
    // }

    // 44100 Hz clock
    pub fn clock(&mut self, interrupt_registers: &mut InterruptController) -> CdRomResult<()> {
        self.current_audio_sample = (0, 0);

        self.advance_drive_state()?;
        self.advance_command_state();

        let interrupt_pending = self.interrupts.pending();
        if !self.interrupts.prev_pending && interrupt_pending {
            // Flag a CD-ROM interrupt on any 0->1 transition
            // TODO apparently there should be a small delay before the interrupt flag is set in I_STAT?
            // interrupt_registers.set_interrupt_flag(InterruptType::CdRom);
            interrupt_registers.set_cdrom();
            log::debug!("CD-ROM INT{} generated", self.interrupts.enabled & self.interrupts.flags);
        }
        self.interrupts.prev_pending = interrupt_pending;

        Ok(())
    }

    fn advance_drive_state(&mut self) -> CdRomResult<()> {
        self.drive_state = match self.drive_state {
            DriveState::Stopped => DriveState::Stopped,
            DriveState::SpinningUp { cycles_remaining: 1, next: SpinUpNextState::Pause } => {
                log::debug!(
                    "Drive finished spinning up; generating INT2 and pausing at start of disc"
                );
                DriveState::Paused { time: CdTime::ZERO, int2_queued: true }
            }
            DriveState::SpinningUp {
                cycles_remaining: 1,
                next: SpinUpNextState::Seek(time, seek_next),
            } => {
                log::debug!("Drive finished spinning up, now seeking to {time}");
                let seek_cycles =
                    cmp::max(seek::MIN_SEEK_CYCLES, seek::estimate_seek_cycles(CdTime::ZERO, time));
                DriveState::Seeking {
                    destination: time,
                    cycles_remaining: seek_cycles,
                    next: seek_next,
                }
            }
            DriveState::SpinningUp { cycles_remaining, next } => {
                DriveState::SpinningUp { cycles_remaining: cycles_remaining - 1, next }
            }
            DriveState::Seeking {
                destination,
                cycles_remaining: 1,
                next: SeekNextState::Pause,
            } => {
                log::debug!("Drive finished seeking to {destination}; generating INT2 and pausing");
                DriveState::Paused { time: destination, int2_queued: true }
            }
            DriveState::Seeking { destination, cycles_remaining: 1, next: SeekNextState::Read } => {
                log::debug!("Drive finished seeking to {destination}; preparing to read");
                DriveState::PreparingToRead {
                    time: destination,
                    cycles_remaining: 5 * self.drive_mode.speed.cycles_between_sectors(),
                }
            }
            DriveState::Seeking { destination, cycles_remaining: 1, next: SeekNextState::Play } => {
                log::debug!("Drive finished seeking to {destination}; preparing to read");
                DriveState::PreparingToPlay {
                    time: destination,
                    cycles_remaining: 5 * self.drive_mode.speed.cycles_between_sectors(),
                }
            }
            DriveState::Seeking { destination, cycles_remaining, next } => {
                DriveState::Seeking { destination, cycles_remaining: cycles_remaining - 1, next }
            }
            DriveState::PreparingToRead { time, cycles_remaining: 1 } => {
                self.xa_adpcm.clear_buffers();
                self.read_data_sector(time)?
            }
            DriveState::PreparingToRead { time, cycles_remaining } => {
                DriveState::PreparingToRead { time, cycles_remaining: cycles_remaining - 1 }
            }
            DriveState::Reading(state) => self.progress_read_state(state)?,
            DriveState::PreparingToPlay { time, cycles_remaining: 1 } => {
                self.read_audio_sector(PlayState::new(time), true)?
            }
            DriveState::PreparingToPlay { time, cycles_remaining } => {
                DriveState::PreparingToPlay { time, cycles_remaining: cycles_remaining - 1 }
            }
            DriveState::Playing(state) => self.progress_play_state(state)?,
            DriveState::Paused { time, mut int2_queued } => {
                if int2_queued && !self.interrupts.int_queued() {
                    self.int2(&[stat!(self)]);
                    int2_queued = false;
                }

                DriveState::Paused { time, int2_queued }
            }
        };

        Ok(())
    }

    fn advance_command_state(&mut self) {
        self.command_state = match self.command_state {
            CommandState::Idle => CommandState::Idle,
            CommandState::CommandQueued { command, cycles } => {
                if !self.interrupts.int_queued() {
                    CommandState::ReceivingCommand { command, cycles_remaining: cycles }
                } else {
                    // The controller will not acccept a command if any interrupts are queued
                    CommandState::CommandQueued { command, cycles }
                }
            }
            CommandState::ReceivingCommand { command, cycles_remaining: 1 } => {
                self.execute_command(command)
            }
            CommandState::ReceivingCommand { command, cycles_remaining } => {
                CommandState::ReceivingCommand { command, cycles_remaining: cycles_remaining - 1 }
            }
            CommandState::GeneratingSecondResponse { command, cycles_remaining: 1 } => {
                if !self.interrupts.int_queued() {
                    self.generate_second_response(command)
                } else {
                    // If an interrupt is pending, the controller waits until it is cleared
                    CommandState::GeneratingSecondResponse { command, cycles_remaining: 1 }
                }
            }
            CommandState::GeneratingSecondResponse { command, cycles_remaining } => {
                CommandState::GeneratingSecondResponse {
                    command,
                    cycles_remaining: cycles_remaining - 1,
                }
            }
        };
    }

    fn execute_command(&mut self, command: Command) -> CommandState {
        log::debug!("Executing command {command:?}");

        let new_state = match command {
            Command::Demute => self.execute_demute(),
            Command::GetId => self.execute_get_id(),
            Command::GetLocL => self.execute_get_loc_l(),
            Command::GetLocP => self.execute_get_loc_p(),
            Command::GetStat => self.execute_get_stat(),
            Command::GetTD => self.execute_get_td(),
            Command::GetTN => self.execute_get_tn(),
            Command::Init => self.execute_init(),
            Command::MotorOn => self.execute_motor_on(),
            Command::Mute => self.execute_mute(),
            Command::Pause => self.execute_pause(),
            Command::Play => self.execute_play(),
            Command::ReadN | Command::ReadS => self.execute_read(),
            Command::ReadToc => self.execute_read_toc(),
            Command::SeekL | Command::SeekP => self.execute_seek(),
            Command::SetFilter => self.execute_set_filter(),
            Command::SetLoc => self.execute_set_loc(),
            Command::SetMode => self.execute_set_mode(),
            Command::Stop => self.execute_stop(),
            Command::Test => self.execute_test(),
        };

        self.parameter_fifo.reset();

        log::debug!("  New state: {new_state:?}");

        new_state
    }

    fn generate_second_response(&mut self, command: Command) -> CommandState {
        log::debug!("Generating second response for command {command:?}");

        match command {
            Command::GetId => self.get_id_second_response(),
            Command::Init => self.init_second_response(),
            Command::Pause => self.pause_second_response(),
            Command::ReadToc => self.read_toc_second_response(),
            Command::Stop => self.stop_second_response(),
            _ => panic!("Invalid state, command {command:?} should not send a second response"),
        }
    }

    // $19: Test(sub_function) -> varies based on sub-function
    // Only sub-function $20 (get CD controller ROM version) is implemented
    fn execute_test(&mut self) -> CommandState {
        if self.parameter_fifo.len() != 1 {
            self.int5(&[stat!(self, ERROR), status::INVALID_COMMAND]);
            return CommandState::Idle;
        }

        match self.parameter_fifo.pop() {
            // $04: Start checking for SCEx string and reset SCEx counters
            // Some games (e.g. Spyro 3) use this and $05 for mod chip detection. They execute $04
            // while the drive is running, then execute $05 after a few seconds and validate that
            // the drive did not successfully read an 'SCEx' string.
            0x04 => {
                self.int3(&[stat!(self)]);

                // The SCEx string is contained in the lead-in area, and I don't think the drive
                // will ever re-read the lead-in after booting? Unless a Reset command is executed
                self.scex_read = false;
            }
            // $05: Get SCEx counters
            0x05 => {
                // First value is number of 'Sxxx' strings read and second value is number of 'SCEx' strings
                // Pretend they are always equal
                if self.scex_read {
                    self.int3(&[0x01, 0x01]);
                } else {
                    self.int3(&[0x00, 0x00]);
                }
            }
            // $20: Get controller BIOS version
            0x20 => {
                // TODO use a different BIOS version?
                self.int3(&[0x95, 0x07, 0x24, 0xC1]);
            }
            other => todo!("Test sub-function {other:02X}"),
        }

        CommandState::Idle
    }

    pub fn load<T: Addressable>(&mut self, offset: u32) -> T {
        let width = T::width() as usize;
        if width != 1 {
            error!(
                "cdrom load width other than 1 byte not impl, got: {:?}",
                T::width()
            );
        }
        let result = self.read_port(offset);
        T::from_u32(result as u32)
    }

    pub fn read_port(&mut self, address: u32) -> u8 {
        log::trace!("CD-ROM register read: {address:08X}.{}", self.index);

        match (address & 3, self.index) {
            (0, _) => {
                // $1F801800 R: Index/status register
                self.read_status_register()
            }
            (1, _) => {
                // $1F801801 R: Response FIFO
                self.read_response_fifo()
            }
            (2, _) => {
                // $1F801802 R: Data FIFO
                self.read_data_fifo()
            }
            (3, 0 | 2) => {
                // $1F801803.0/2 R: Interrupts enabled register
                self.interrupts.read_enabled()
            }
            (3, 1 | 3) => {
                // $1F801803.1/3 R: Interrupt flags register
                self.interrupts.read_flags()
            }
            _ => panic!("Invalid CD-ROM read: address {address:08X}, index {}", self.index),
        }
    }

    pub fn store<T: Addressable>(&mut self, offset: u32, value: T) {
        let width = T::width() as usize;
        if width != 1 {
            panic!(
                "cdrom store width other than 1 byte not impl, got: {:?}",
                T::width()
            );
        }
        let v = value.as_u32() as u8;
        self.write_port(offset, v);
        // let bank_index = cdrom.addr.current_bank();

    }


    pub fn write_port(&mut self, address: u32, value: u8) {
        log::trace!("CD-ROM register write: {address:08X}.{} {value:02X}", self.index);

        match (address & 3, self.index) {
            (0, _) => {
                // $1F801800 W: Index/status register
                self.write_index_register(value);
            }
            (1, 0) => {
                // $1F801801.0 W: Command register
                self.write_command(value);
            }
            (1, 3) => {
                // $1F801801.3 W: Right CD to Right SPU volume
                log::debug!("R CD to R SPU volume: {value:02X}");
                self.next_cd_to_spu_volume[1][1] = value;
            }
            (2, 0) => {
                // $1F801802.0 W: Parameter FIFO
                self.write_parameter_fifo(value);
            }
            (2, 1) => {
                // $1F801802.1 W: Interrupts enabled register
                self.interrupts.write_enabled(value);
            }
            (2, 2) => {
                // $1F801802.2 W: Left CD to Left SPU volume
                log::debug!("L CD to L SPU volume: {value:02X}");
                self.next_cd_to_spu_volume[0][0] = value;
            }
            (2, 3) => {
                // $1F801802.3 W: Right CD to Left SPU volume
                log::debug!("R CD to L SPU volume: {value:02X}");
                self.next_cd_to_spu_volume[0][1] = value;
            }
            (3, 0) => {
                // $1F801803.0 W: Request register
                self.write_request_register(value);
            }
            (3, 1) => {
                // $1F801803.1 W: Interrupt flags register
                self.interrupts.write_flags(value, &mut self.parameter_fifo);
            }
            (3, 2) => {
                // $1F801803.2 W: Left CD to Right SPU volume
                log::debug!("L CD to R SPU volume: {value:02X}");
                self.next_cd_to_spu_volume[1][0] = value;
            }
            (3, 3) => {
                // $1F801803.3 W: Apply audio volume changes
                self.write_apply_volume_register(value);
            }
            _ => todo!("CD-ROM write {address:08X}.{} {value:02X}", self.index),
        }
    }

    pub fn read_data_fifo(&mut self) -> u8 {
        self.data_fifo.pop()
    }

    fn read_status_register(&self) -> u8 {
        // TODO Bit 2: XA-ADPCM FIFO not empty (hardcoded to 0)
        let receiving_command = matches!(
            self.command_state,
            CommandState::CommandQueued { .. } | CommandState::ReceivingCommand { .. }
        );
        let status = self.index
            | (u8::from(self.parameter_fifo.empty()) << 3)
            | (u8::from(!self.parameter_fifo.full()) << 4)
            | (u8::from(!self.response_fifo.fully_consumed()) << 5)
            | (u8::from(!self.data_fifo.fully_consumed()) << 6)
            | (u8::from(receiving_command) << 7);

        log::debug!("Status read: {status:02X}");

        status
    }

    fn write_index_register(&mut self, value: u8) {
        // Only bits 0-1 (index) are writable
        self.index = value & 3;
        log::trace!("Index changed to {}", self.index);
    }

    fn write_command(&mut self, command_byte: u8) {
        let std_receive_cycles = match self.drive_state {
            DriveState::Stopped => RECEIVE_COMMAND_CYCLES_STOPPED,
            _ => RECEIVE_COMMAND_CYCLES_RUNNING,
        };

        let (command, cycles) = match command_byte {
            0x01 => (Command::GetStat, std_receive_cycles),
            0x02 => (Command::SetLoc, std_receive_cycles),
            0x03 => (Command::Play, std_receive_cycles),
            0x06 => (Command::ReadN, std_receive_cycles),
            0x07 => (Command::MotorOn, std_receive_cycles),
            0x08 => (Command::Stop, std_receive_cycles),
            0x09 => (Command::Pause, std_receive_cycles),
            0x0A => (Command::Init, INIT_COMMAND_CYCLES),
            0x0B => (Command::Mute, std_receive_cycles),
            0x0C => (Command::Demute, std_receive_cycles),
            0x0D => (Command::SetFilter, std_receive_cycles),
            0x0E => (Command::SetMode, std_receive_cycles),
            0x10 => (Command::GetLocL, std_receive_cycles),
            0x11 => (Command::GetLocP, std_receive_cycles),
            0x13 => (Command::GetTN, std_receive_cycles),
            0x14 => (Command::GetTD, std_receive_cycles),
            0x15 => (Command::SeekL, std_receive_cycles),
            0x16 => (Command::SeekP, std_receive_cycles),
            0x19 => (Command::Test, std_receive_cycles),
            0x1A => (Command::GetId, std_receive_cycles),
            0x1B => (Command::ReadS, std_receive_cycles),
            0x1E => (Command::ReadToc, INIT_COMMAND_CYCLES),
            _ => todo!("Command byte {command_byte:02X}"),
        };
        self.command_state = if self.interrupts.int_queued() {
            CommandState::CommandQueued { command, cycles }
        } else {
            CommandState::ReceivingCommand { command, cycles_remaining: cycles }
        };

        log::debug!("Received command, new state: {:?}", self.command_state);
    }

    fn read_response_fifo(&mut self) -> u8 {
        let value = self.response_fifo.pop();
        log::debug!("Response FIFO read: {value:02X}");
        value
    }

    fn write_parameter_fifo(&mut self, value: u8) {
        self.parameter_fifo.push(value);
        log::debug!("  Parameter FIFO write (idx {}): {value:02X}", self.parameter_fifo.len() - 1);
    }

    #[allow(clippy::unused_self)]
    fn write_request_register(&mut self, value: u8) {
        if bits!(value, 5) {
            todo!("SMEN bit set in request register (command start interrupt)");
        }

        // TODO BFRD bit: Set by the host to accept a sector into the data FIFO (?)

        log::debug!("Request register write: {value:02X}");
        log::debug!("  SMEN: {}", bits!(value, 5));
        log::debug!("  BFRD: {}", bits!(value, 7));
    }

    fn write_apply_volume_register(&mut self, value: u8) {
        self.xa_adpcm.muted = bits!(value, 0);

        if bits!(value, 5) {
            self.cd_to_spu_volume = self.next_cd_to_spu_volume;
        }

        log::debug!("Apply volume write: {value:02X}");
        log::debug!("  ADPCM muted: {}", self.xa_adpcm.muted);
        log::debug!("  Applied CD-to-SPU volume changes: {}", bits!(value, 5));
    }

    fn read_sector_atime(&mut self, time: CdTime) -> CdRomResult<()> {
        let disc =
            self.disc.as_mut().expect("read_sector_atime() called with no disc in the drive");

        let Some(track) = disc.find_track_by_time(time) else {
            // TODO INT4+pause at disc end
            todo!("Read to end of disc");
        };

        let track_number = track.id;
        let relative_time = time - CdTime::from_frames(track.start_sector as u32);

        log::debug!("Reading sector at atime {time}, track {track_number} time {relative_time}");

        disc.read_sector(time, self.sector_buffer.as_mut())?;

        Ok(())
    }

    pub fn current_audio_sample(&self) -> (i16, i16) {
        if self.audio_muted { (0, 0) } else { self.current_audio_sample }
    }

    pub fn spu_volume_matrix(&self) -> [[u8; 2]; 2] {
        self.cd_to_spu_volume
    }

    pub fn take_disc(&mut self) -> Option<Image> {
        self.disc.take()
    }

    pub fn change_disc(&mut self, disc: Option<Image>) {
        self.disc = disc;
        self.shell_opened = true;
        self.drive_state = DriveState::Stopped;

        self.int5(&[stat!(self), status::SHELL_OPENED]);
        // self.drive_state = DriveState::SpinningUp { cycles_remaining: SPIN_UP_CYCLES, next:  SpinUpNextState::Pause};
    }

    pub fn close_tray(&mut self) {
        self.shell_opened = false;
        self.drive_state = DriveState::SpinningUp { cycles_remaining: SPIN_UP_CYCLES, next:  SpinUpNextState::Pause};
        // self.int5(&[stat!(self), self.read_status_register()]);
    }
    // pub fn open_tray(&mut self) {
    //     self.shell_opened = true;
    //     self.drive_state = DriveState::Stopped;
    //     self.int5(&[stat!(self), status::SHELL_OPENED]);
    // }
}

fn bcd_to_binary(value: u8) -> u8 {
    10 * (value >> 4) + (value & 0xF)
}

fn binary_to_bcd(value: u8) -> u8 {
    ((value / 10) << 4) | (value % 10)
}

/*#[derive(Serialize, Deserialize)]
pub struct CDRom {
    addr: AddressReg,
    stat: StatusReg,
    mode: ModeReg,
    req: RequestReg,

    mute: bool,

    cmd: Option<u8>,
    cmd_state: CmdState,
    pending_cmd: Option<u8>,
    cmd_delay: u32,
    pending_params: ArrayVec<u8, 16>,
    cmd_params: ArrayVec<u8, 16>,
    results: ArrayVec<u8, 16>,

    pub disk: Option<Image>,
    pub seekloc: Option<u64>,
    data_buffer: VecDeque<u8>,
    data_pos: u32,
    last_sector_header: [u8; 8],
    pub read_state: ReadState,
    read_delay: u32,
    irq_mask: IrqMask,
    irq_pending: IrqPending,

    pending_volume: VolumeReg,
    volume: VolumeReg,
    // hinsts: HINTSTS,
    // audio_muted: bool,
    // filter_file: u8,
    // filter_channel: u8,
    audio_buffer: VecDeque<[i16; 2]>,

    xa: XaState,
    last_sample: [i16; 2], // Left, Right, Mono
                           // adpcm_history: [AdpcmHistory; 3],
                           // high_res_resamplers: [HighResResampler; 3],
                           // low_res_resamplers: [LowResResampler; 3],
}

impl CDRom {
    pub fn new(file: Option<String>) -> Self {
        let image = file.map(|path| Image::new(path));
        Self {
            addr: AddressReg(0x18),
            stat: StatusReg(0),
            mode: ModeReg::default(),
            req: RequestReg::default(),

            mute: false,
            cmd: None,
            cmd_state: CmdState::RecvCmd,
            pending_cmd: None,
            cmd_delay: 0,
            pending_params: ArrayVec::default(),
            cmd_params: ArrayVec::default(),
            results: ArrayVec::default(),

            // hinsts: HINTSTS::default(),
            disk: image,
            seekloc: None,
            data_buffer: VecDeque::default(),
            data_pos: 0,
            last_sector_header: [0; 8],
            read_state: ReadState::Idle,
            read_delay: 0,
            irq_mask: IrqMask(0),
            irq_pending: IrqPending(0),

            pending_volume: VolumeReg {
                l2l_volume: 0x80,
                l2r_volume: 0x0,
                r2l_volume: 0x80,
                r2r_volume: 0x0,
            },
            volume: VolumeReg {
                l2l_volume: 0x80,
                l2r_volume: 0x0,
                r2l_volume: 0x80,
                r2r_volume: 0x0,
            },

            // filter_file: 0,
            // filter_channel: 0,
            audio_buffer: VecDeque::default(),
            xa: XaState::new(),
            last_sample: [0, 0], // adpcm_history: Default::default(),
                                 // high_res_resamplers: Default::default(),
                                 // low_res_resamplers: Default::default(),
        }
    }

    pub fn get_region(&mut self) -> Region {
        let region = if let Some(disk) = self.disk.as_mut() {
            let serial = extract_serial_number(disk.cache.as_mut().unwrap());
            if let Some(serial) = serial {
                serial.region()
            } else {
                None
            }
        } else {
            None
        };
        region.unwrap_or(Region::NorthAmerica)
    }

    // ---------------------- Regs IO --------------------------------------------------
    pub fn write_request(&mut self, v: u8) {
        self.req.0 = v;

        if !self.req.want_data() {
            self.data_pos = 0;
        }
    }

    pub fn read_addr(&mut self) -> u8 {
        let mut addr = self.addr.clone();
        addr.set_param_empty(self.pending_params.is_empty());
        addr.set_param_write_ready(!self.pending_params.is_full());
        addr.set_result_read_ready(!self.results.is_empty());
        addr.set_data_request(self.req.want_data() && !self.data_buffer.is_empty());
        addr.set_busy_status(self.cmd_state != CmdState::RecvCmd);
        addr.0
    }

    pub fn load<T: Addressable>(&mut self, offset: u32) -> T {
        let width = T::width() as usize;
        if offset == 2 {
            return self.read_sector_data::<T>();
        }
        if width != 1 {
            error!(
                "cdrom load width other than 1 byte not impl, got: {:?}",
                T::width()
            );
        }
        let result = match offset {
            0 => self.read_addr(),
            1 => self.consume_result_byte(),
            3 => match self.addr.current_bank() {
                0 | 2 => self.irq_mask.0,
                1 | 3 => self.irq_pending.0 | 0xe0, // bits 5-7 are always 1
                _ => unreachable!(""),
            },
            _ => unreachable!(""),
        };
        T::from_u32(result as u32)
    }

    pub fn write_param(&mut self, param: u8) {
        self.pending_params.push(param);
    }

    pub fn ack_interrupt(system: &mut System, v: u8) {
        let cdrom = &mut system.cdrom;
        let ack = AckInterrupt(v);

        cdrom.irq_pending.0 &= !ack.int_clear();
        // let ints = cdrom.irq_pending.ints();
        // irq
        // cdrom.irq_pending.set_ints(ints & !ack.int_clear());
        // cdrom.irq_pending.set_ints(ints & !ack.int_clear());
        // cdrom.irq_pending.set_ints(0);

        if ack.param_clear() {
            cdrom.pending_params.clear();
        }

        if cdrom.irq_pending.ints() == 0 && cdrom.cmd.is_none() && cdrom.pending_cmd.is_some() {
            let pending_cmd = cdrom.pending_cmd.take().unwrap();
            cdrom.results.clear();
            Self::begin_command(system, pending_cmd);
        }
    }

    pub fn write_adpcm_ctrl(&mut self, v: u8) {
        let ctrl = ADPCTL(v);
        if ctrl.chngatv() {
            self.volume = self.pending_volume.clone()
        }
    }

    pub fn store<T: Addressable>(system: &mut System, offset: u32, value: T) {
        let cdrom = &mut system.cdrom;
        let width = T::width() as usize;
        if width != 1 {
            panic!(
                "cdrom store width other than 1 byte not impl, got: {:?}",
                T::width()
            );
        }
        let v = value.as_u32() as u8;
        let bank_index = cdrom.addr.current_bank();

        match offset {
            0 => cdrom.addr.set_current_bank(v),
            1 => match bank_index {
                0 => Self::write_command(system, v),
                1 => {
                    warn!("WRDATA not implemented");
                } // wrdata
                2 => {
                    warn!("CI not implemented!")
                }
                3 => cdrom.pending_volume.r2r_volume = v, // FIXME: volume pending?
                _ => unreachable!(),
            },
            2 => match bank_index {
                0 => cdrom.write_param(v),
                1 => {
                    cdrom.irq_mask.0 = v;
                    // cdrom.irq_mask = cdrom.irq_mask.set_int_enable(v);
                }
                2 => cdrom.pending_volume.l2l_volume = v,
                3 => cdrom.pending_volume.r2l_volume = v,
                _ => unreachable!(),
            },
            3 => match bank_index {
                0 => cdrom.write_request(v),
                1 => Self::ack_interrupt(system, v),
                2 => cdrom.pending_volume.l2r_volume = v,
                3 => cdrom.write_adpcm_ctrl(v),
                _ => unreachable!(),
            },
            _ => unreachable!(),
        };
    }

    pub fn write_command(system: &mut System, opcode: u8) {
        let cdrom = &mut system.cdrom;
        if cdrom.cmd.is_some() && opcode != 0x09 {
            let active_cmd = cdrom.cmd.unwrap();
            warn!(
                "new command {:X} when another in progress ({:X})",
                opcode, active_cmd
            );
        }

        if cdrom.cmd.is_none() && cdrom.irq_pending.ints() == 0 {
            Self::begin_command(system, opcode);
        } else {
            system.cdrom.pending_cmd = Some(opcode);
        }
    }

    pub fn begin_command(system: &mut System, opcode: u8) {
        let cdrom = &mut system.cdrom;
        cdrom.cmd = Some(opcode);
        cdrom.cmd_state = CmdState::RecvCmd;
        cdrom.cmd_params = cdrom.pending_params.clone();
        cdrom.pending_params.clear();
        Self::step_command(system);
    }

    pub fn finish_command(&mut self) {
        self.cmd_params.clear();
        self.cmd_state = CmdState::RecvCmd;
        self.stat.set_error(false);
        self.cmd = None;
    }

    pub fn step_command(system: &mut System) {
        let cdrom = &mut system.cdrom;
        let Some(cmd) = cdrom.cmd else {
            return;
        };
        cdrom.results.clear();

        match cmd {
            // 0x00 => self.cmd_unused(),
            0x01 => Self::cmd_nop(system),
            0x02 => Self::cmd_setloc(system),
            0x03 => Self::cmd_play(system), // cmd play
            0x06 => Self::cmd_readn(system),
            0x07 => Self::cmd_motor_on(system),
            0x08 => Self::cmd_stop(system),
            0x09 => Self::cmd_pause(system),
            0x0a => Self::cmd_init(system),
            0x0b => Self::cmd_mute(system),
            0x0c => Self::cmd_demute(system),
            0x0d => Self::cmd_set_filter(system),
            0x0e => Self::cmd_setmode(system),
            0x10 => Self::cmd_get_locl(system),
            0x11 => Self::cmd_get_locp(system),
            0x13 => Self::cmd_gettn(system),
            0x14 => Self::cmd_gettd(system),
            0x15 => Self::cmd_seekl(system),
            0x16 => Self::cmd_seekl(system), // seekp
            0x19 => Self::cmd_test(system),
            0x1a => Self::cmd_getid(system),
            0x1b => Self::cmd_readn(system), // TODO: should be reads
            0x1e => Self::cmd_readtoc(system), // TODO: should be reads

            _ => {
                warn!("Unhandled command: 0x{:x}", cmd);
                cdrom.push_error(DriveError::InvalidCommand);
                cdrom.finish_command();
                Self::set_interrupt(system, 5);
            }
        };
    }

    // pub fn cmd_unused(&mut self) -> CommandResponse {
    //     // self.set_int(5);
    //     // self.response_idx = 2;
    //     // self.response_buffer[0] = 0x11;
    //     // self.response_buffer[1] = 0x40;
    //     // self.response_read_idx = 0;
    //     // self.hsts.set_result_read_ready(true);
    //     CommandResponse::new().int5([0x11, 0x40], AVG_1ST_RESP_GENERIC)
    // }

    // ---------------------------- Commands --------------------------------------=

    pub fn push_result_byte(&mut self, byte: u8) {
        if self.results.is_full() {
            warn!("fifo is full");
            self.results.pop();
        }
        self.results.push(byte);
    }

    pub fn push_result_slice(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.push_result_byte(*b);
        }
    }

    pub fn set_interrupt(system: &mut System, it: u8) {
        let cdrom = &mut system.cdrom;
        if cdrom.irq_pending.ints() != 0 {
            warn!(
                "unacknowledged interrupt: {:X} -> {:X}",
                cdrom.irq_pending.ints(),
                it
            );
        }
        cdrom.irq_pending.0 = it;
        // cdrom.irq_pending.set_ints(it);

        // let pending = cdrom.irq_pending.ints();
        // let mask = cdrom.irq_mask.int_enable();
        if cdrom.irq_pending.0 & cdrom.irq_mask.0 != 0 {
            system.irqctl.set_cdrom();
        }
    }

    pub fn push_error(&mut self, err: DriveError) {
        let mut stat = self.stat;
        stat.set_error(true);
        stat.set_seek_error(err == DriveError::SeekFailed);
        self.push_result_byte(stat.0);
        self.push_result_byte(err.code());
    }

    pub fn assert_param_count(system: &mut System, cmd_name: &str, expected: usize) -> bool {
        if system.cdrom.cmd_params.len() == expected {
            return true;
        }
        warn!(
            "{}: wrong parameter count: expectd {}, got {}",
            cmd_name,
            expected,
            system.cdrom.cmd_params.len()
        );
        system.cdrom.push_error(DriveError::WrongParameterCount);
        Self::set_interrupt(system, 5);
        system.cdrom.finish_command();
        return false;
    }

    // or get_stat
    pub fn cmd_nop(system: &mut System) {
        let cdrom = &mut system.cdrom;
        match cdrom.cmd_state {
            CmdState::RecvCmd => {
                cdrom.cmd_delay = CDROM_AVG_DELAY_CYCLES;
                cdrom.cmd_state = CmdState::Resp1;
            }
            CmdState::Resp1 => {
                let stat = cdrom.stat;
                cdrom.stat.set_shell_open(false);
                cdrom.push_result_byte(stat.0);

                info!("cmd_nop {:?}", stat);
                Self::set_interrupt(system, 3);
                let cdrom = &mut system.cdrom;
                cdrom.finish_command();
            }
            _ => unreachable!(),
        }
        // nop, clears tray open bit, response: INT3: status
        // if !self.parameters.is_empty() {
        //     return error_response(&self.stat, 0x20, "nop takes no params");
        // }
        // CommandResponse::new().int3([self.stat.0], AVG_1ST_RESP_GENERIC)
    }

    pub fn cmd_setloc(system: &mut System) {
        let cdrom = &mut system.cdrom;
        match cdrom.cmd_state {
            CmdState::RecvCmd => {
                cdrom.cmd_delay = CDROM_AVG_DELAY_CYCLES;
                cdrom.cmd_state = CmdState::Resp1;
            }
            CmdState::Resp1 => {
                if !Self::assert_param_count(system, "cmd_setloc", 3) {
                    return;
                }
                let cdrom = &mut system.cdrom;
                let ff = from_bcd(cdrom.cmd_params.pop().unwrap()).expect("ok");
                let ss = from_bcd(cdrom.cmd_params.pop().unwrap()).expect("ok");
                let mm = from_bcd(cdrom.cmd_params.pop().unwrap()).expect("ok");
                info!("setloc amm: {mm} ass: {ss} asect: {ff}");

                cdrom.seekloc = Some(pos_to_sectors(mm, ss, ff));
                cdrom.push_result_byte(cdrom.stat.0);
                Self::set_interrupt(system, 3);
                system.cdrom.finish_command();
            }
            _ => unreachable!(),
        }
    }

    pub fn cmd_test(system: &mut System) {
        let cdrom = &mut system.cdrom;
        match cdrom.cmd_state {
            CmdState::RecvCmd => {
                cdrom.cmd_delay = CDROM_AVG_DELAY_CYCLES;
                cdrom.cmd_state = CmdState::Resp1;
            }
            CmdState::Resp1 => {
                if !Self::assert_param_count(system, "cmd_test", 1) {
                    return;
                }
                let cdrom = &mut system.cdrom;
                let subcmd = cdrom.cmd_params.pop().unwrap();
                match subcmd {
                    0x20 => {
                        // INT3(yy,mm,dd,ver) ;Get cdrom BIOS date/version (yy,mm,dd,ver) INT3(yy,mm,dd,ver) ;Get cdrom BIOS date/version (yy,mm,dd,ver)
                        info!("get version");
                        cdrom.push_result_slice(&CDROM_DATE_VERSION);
                        Self::set_interrupt(system, 3);
                        system.cdrom.finish_command();
                        // CommandResponse::new().int3([149, 5, 22, 193], AVG_1ST_RESP_GENERIC)
                    }
                    _ => panic!("Unhandled 0x19 (test) subcmd: 0x{:x}", subcmd),
                }
            }
            _ => unreachable!(),
        }
    }

    pub fn cmd_seekl(system: &mut System) {
        let cdrom = &mut system.cdrom;
        match cdrom.cmd_state {
            CmdState::RecvCmd => {
                cdrom.cmd_delay = CDROM_AVG_DELAY_CYCLES;
                cdrom.cmd_state = CmdState::Resp1;
                cdrom.stat.set_seek(true);
                cdrom.stat.set_spindle_motor(true);
            }
            CmdState::Resp1 => {
                let Some(loc) = cdrom.seekloc else {
                    panic!("no seekloc!")
                };
                info!("debug seekl: loc={}", loc);
                let cdrom = &mut system.cdrom;
                cdrom.push_result_byte(cdrom.stat.0);
                cdrom.cmd_delay = CDROM_SEEKL_DELAY_CYCLES;
                Self::set_interrupt(system, 3);
                system.cdrom.cmd_state = CmdState::Resp2;
            }
            CmdState::Resp2 => {
                let disk = cdrom.disk.as_mut().unwrap();
                disk.seek(cdrom.seekloc.unwrap());
                cdrom.seekloc = None;
                cdrom.push_result_byte(cdrom.stat.0);
                cdrom.stat.set_seek(false);
                Self::set_interrupt(system, 2);
                system.cdrom.finish_command();
            }
        }
    }
    // pub fn cmd_seekl(&mut self) -> CommandResponse {
    //
    //     let mut seeking = self.stat.clone();
    //     seeking.set_seek(true);
    //     self.stat.set_seek(false);
    //     CommandResponse::new()
    //         .int3([seeking.0], AVG_1ST_RESP_GENERIC)
    //         .int2([self.stat.0], AVG_1ST_RESP_GENERIC + AVG_2ND_RESP_SEEKL)
    // }

    // pub fn cmd_setmode(&mut self) -> CommandResponse {
    //     if self.parameters.len() != 1 {
    //         return error_response(&self.stat, 0x20, "setmode takes 1 params");
    //     }
    //     let mode = self.parameters[0];
    //
    //     self.mode.0 = mode;
    //
    //
    //     CommandResponse::new().int3([self.stat.0], AVG_1ST_RESP_GENERIC)
    // }

    pub fn cmd_setmode(system: &mut System) {
        let cdrom = &mut system.cdrom;
        match cdrom.cmd_state {
            CmdState::RecvCmd => {
                cdrom.cmd_delay = CDROM_AVG_DELAY_CYCLES;
                cdrom.cmd_state = CmdState::Resp1;
            }
            CmdState::Resp1 => {
                if !Self::assert_param_count(system, "cmd_setmode", 1) {
                    return;
                }
                let cdrom = &mut system.cdrom;
                let mode_byte = cdrom.cmd_params.pop().unwrap();
                cdrom.mode.0 = mode_byte;
                info!("setMode mode={:?}", cdrom.mode);
                cdrom.push_result_byte(cdrom.stat.0);
                // if cdrom.mode.auto_pause() {
                //     warn!("auto pause not implemented");
                // }
                cdrom
                    .xa
                    .set_mode(cdrom.mode.xa_adpcm(), cdrom.mode.xa_filter());
                Self::set_interrupt(system, 3);
                system.cdrom.finish_command();
            }
            _ => unreachable!(),
        }
    }
    pub fn cmd_set_filter(system: &mut System) {
        let cdrom = &mut system.cdrom;
        match cdrom.cmd_state {
            CmdState::RecvCmd => {
                cdrom.cmd_delay = CDROM_AVG_DELAY_CYCLES;
                cdrom.cmd_state = CmdState::Resp1;
            }
            CmdState::Resp1 => {
                if !Self::assert_param_count(system, "cmd_set_filter", 2) {
                    return;
                }
                let cdrom = &mut system.cdrom;
                let channel = cdrom.cmd_params.pop().unwrap();
                let file = cdrom.cmd_params.pop().unwrap();

                info!("setfilter file: 0x{:X} channel: 0x{:X}", file, channel);
                cdrom.xa.set_filter(file, channel);
                // cdrom.filter_file = file;
                // cdrom.filter_channel = channel;
                cdrom.push_result_byte(cdrom.stat.0);
                Self::set_interrupt(system, 3);
                system.cdrom.finish_command();
            }
            _ => unreachable!(),
        }
    }
    // pub fn cmd_set_filter(&mut self) -> CommandResponse {
    //     if self.parameters.len() != 2 {
    //         return error_response(&self.stat, 0x20, "setfilter takes 2 params");
    //     }
    //     let file = self.parameters[0];
    //     let channel = self.parameters[1];
    //
    //     self.filter_file = file;
    //     self.filter_channel = channel;
    //
    //
    //     CommandResponse::new().int3([self.stat.0], AVG_1ST_RESP_GENERIC)
    // }

    pub fn cmd_get_locp(system: &mut System) {
        let cdrom = &mut system.cdrom;
        match cdrom.cmd_state {
            CmdState::RecvCmd => {
                cdrom.cmd_delay = CDROM_AVG_DELAY_CYCLES;
                cdrom.cmd_state = CmdState::Resp1;
            }
            CmdState::Resp1 => {
                let cdrom = &mut system.cdrom;
                let Some(disk) = cdrom.disk.as_ref() else {
                    cdrom.push_error(DriveError::CannotRespond);
                    warn!("locp while no disk");
                    Self::set_interrupt(system, 5);
                    system.cdrom.finish_command();
                    return;
                };

                let bytes = disk.current_position_info();
                cdrom.push_result_slice(&bytes);

                Self::set_interrupt(system, 3);
                system.cdrom.finish_command();
            }
            _ => unreachable!(),
        }
    }
    // pub fn get_locp(&mut self) -> CommandResponse {
    //     if !self.parameters.is_empty() {
    //         return error_response(&self.stat, 0x20, "get_locp doesn't takes parameters");
    //     }
    //
    //     let disk = self.disk.as_ref().expect("get_locp inserted disk");
    //
    //     CommandResponse::new().int3(
    //         disk.current_position_info()
    //             .map(|x| to_bcd(x).expect("track position is valid bcd")),
    //         AVG_1ST_RESP_GENERIC,
    //     )
    // }

    pub fn cmd_get_locl(system: &mut System) {
        let cdrom = &mut system.cdrom;
        match cdrom.cmd_state {
            CmdState::RecvCmd => {
                cdrom.cmd_delay = CDROM_AVG_DELAY_CYCLES;
                cdrom.cmd_state = CmdState::Resp1;
            }
            CmdState::Resp1 => {
                let cdrom = &mut system.cdrom;
                // if cdrom.read_state != ReadState::Reading {
                //     warn!("getlocl while not reading..");
                //     cdrom.push_error(DriveError::CannotRespond);
                //     Self::set_interrupt(system, 5);
                //     system.cdrom.finish_command();
                //     return;
                // };

                info!("get_locl");
                let header = cdrom.last_sector_header;
                cdrom.push_result_slice(&header);
                Self::set_interrupt(system, 3);
                system.cdrom.finish_command();
            }
            _ => unreachable!(),
        }
    }
    // Retrieves 4-byte sector header, plus 4-byte subheader of the current sector
    // pub fn get_locl(&mut self) -> CommandResponse {
    //     if !self.parameters.is_empty() {
    //         return error_response(&self.stat, 0x20, "get_locp doesn't takes parameters");
    //     }
    //     println!("CDROM get_locl!!");
    //
    //     let disk = self.disk.as_mut().expect("get_locl inserted disk");
    //
    //     CommandResponse::new().int3(
    //         disk.get_current_sector_info(),
    //         // .map(|x| to_bcd(x).expect("track position is valid bcd")),
    //         0xAAA401,
    //     )
    // }

    pub fn cmd_motor_on(system: &mut System) {
        let cdrom = &mut system.cdrom;
        match cdrom.cmd_state {
            CmdState::RecvCmd => {
                cdrom.cmd_delay = CDROM_AVG_DELAY_CYCLES;
                cdrom.cmd_state = CmdState::Resp1;
                // cdrom.stat.set_spindle_motor(true);
            }
            CmdState::Resp1 => {
                // TODO: if no disk present fail with int5(stat,80h)
                let cdrom = &mut system.cdrom;
                info!("cmd motoron");
                let already_on = cdrom.stat.spindle_motor();
                if already_on {
                    cdrom.push_error(DriveError::WrongParameterCount);
                    // cdrom.push_result_byte(cdrom.stat.0);
                    system.cdrom.finish_command();
                    Self::set_interrupt(system, 5);
                    return;
                }
                cdrom.stat.set_spindle_motor(true);
                // cdrom.begin_reading();

                cdrom.push_result_byte(cdrom.stat.0);
                cdrom.cmd_state = CmdState::Resp2;
                Self::set_interrupt(system, 3);
            }
            CmdState::Resp2 => {
                cdrom.push_result_byte(cdrom.stat.0);
                Self::set_interrupt(system, 2);
                system.cdrom.finish_command();
            }
        }
    }
    pub fn cmd_readn(system: &mut System) {
        let cdrom = &mut system.cdrom;
        match cdrom.cmd_state {
            CmdState::RecvCmd => {
                cdrom.cmd_delay = CDROM_AVG_DELAY_CYCLES;
                cdrom.cmd_state = CmdState::Resp1;
                cdrom.stat.set_spindle_motor(true);
            }
            CmdState::Resp1 => {
                let cdrom = &mut system.cdrom;
                info!("cmd_readn ");
                cdrom.begin_reading();

                cdrom.push_result_byte(cdrom.stat.0);
                Self::set_interrupt(system, 3);
                system.cdrom.finish_command();
            }
            _ => unreachable!(),
        }
    }
    pub fn cmd_play(system: &mut System) {
        let cdrom = &mut system.cdrom;
        match cdrom.cmd_state {
            CmdState::RecvCmd => {
                cdrom.cmd_delay = CDROM_AVG_DELAY_CYCLES;
                cdrom.cmd_state = CmdState::Resp1;
                cdrom.stat.set_spindle_motor(true);
            }
            CmdState::Resp1 => {
                let cdrom = &mut system.cdrom;
                info!("cmd_play ");
                cdrom.cmd_delay = CDROM_AVG_DELAY_CYCLES;
                let track_num = cdrom.cmd_params.pop();
                if let Some(track_id) = track_num {
                    let track_num = from_bcd(track_id).expect("valid bcd");
                    let track = cdrom
                        .disk
                        .as_ref()
                        .expect("valid image")
                        .get_track_by_number(track_num)
                        .expect("ok");
                    cdrom.seekloc = Some(track.start_sector);
                }
                // let cdrom = &mut system.cdrom;
                cdrom.begin_playing();

                cdrom.push_result_byte(cdrom.stat.0);
                Self::set_interrupt(system, 3);
                system.cdrom.finish_command();
            }
            _ => unreachable!(),
        }
    }
    // pub fn cmd_readn(&mut self) -> CommandResponse {
    //     if !self.parameters.is_empty() {
    //         return error_response(&self.stat, 0x20, "readn doesn't takes parameters");
    //     }
    //
    //     self.stat.set_read(true);
    //     CommandResponse::new()
    //         .int3([self.stat.0], AVG_1ST_RESP_GENERIC)
    //         .int1(AVG_1ST_RESP_GENERIC + self.mode.speed().transform(AVG_RATE_INT1))
    // }

    // pub fn cmd_play(&mut self) -> CommandResponse {
    //     if !self.parameters.is_empty() {
    //         let track = from_bcd(self.parameters[0]).expect("ok");
    //     };
    //
    //     // TODO: play not implemented
    //
    //
    //     self.stat.set_read(true);
    //     self.stat.set_play(true);
    //     CommandResponse::new().int3([self.stat.0], AVG_1ST_RESP_GENERIC)
    //     // .int1( AVG_1ST_RESP_GENERIC + self.mode.speed().transform(AVG_RATE_INT1))
    // }

    // pub fn cmd_reads(&mut self) -> CommandResponse {
    //     if !self.parameters.is_empty() {
    //         return error_response(&self.stat, 0x20, "reads doesn't takes parameters");
    //     }
    //
    //     self.stat.set_read(true);
    //     CommandResponse::new()
    //         .int3([self.stat.0], AVG_1ST_RESP_GENERIC)
    //         .int1(AVG_1ST_RESP_GENERIC + self.mode.speed().transform(AVG_RATE_INT1))
    // }

    pub fn cmd_demute(system: &mut System) {
        let cdrom = &mut system.cdrom;
        match cdrom.cmd_state {
            CmdState::RecvCmd => {
                cdrom.cmd_delay = CDROM_AVG_DELAY_CYCLES;
                cdrom.cmd_state = CmdState::Resp1;
            }
            CmdState::Resp1 => {
                let cdrom = &mut system.cdrom;
                info!("cmd_demute");
                cdrom.mute = false;

                cdrom.push_result_byte(cdrom.stat.0);
                Self::set_interrupt(system, 3);
                system.cdrom.finish_command();
            }
            _ => unreachable!(),
        }
    }
    pub fn cmd_mute(system: &mut System) {
        let cdrom = &mut system.cdrom;
        match cdrom.cmd_state {
            CmdState::RecvCmd => {
                cdrom.cmd_delay = CDROM_AVG_DELAY_CYCLES;
                cdrom.cmd_state = CmdState::Resp1;
            }
            CmdState::Resp1 => {
                let cdrom = &mut system.cdrom;
                info!("cmd_mute");
                cdrom.mute = true;

                cdrom.push_result_byte(cdrom.stat.0);
                Self::set_interrupt(system, 3);
                system.cdrom.finish_command();
            }
            _ => unreachable!(),
        }
    }
    // pub fn cmd_demute(&mut self) -> CommandResponse {
    //     if !self.parameters.is_empty() {
    //         return error_response(&self.stat, 0x20, "pause doesn't takes parameters");
    //     }
    //     // turn on audio streaming to spu
    //     self.audio_muted = false;
    //
    //     CommandResponse::new().int3([self.stat.0], AVG_1ST_RESP_GENERIC)
    // }
    pub fn cmd_pause(system: &mut System) {
        let cdrom = &mut system.cdrom;
        match cdrom.cmd_state {
            CmdState::RecvCmd => {
                cdrom.cmd_delay = CDROM_AVG_DELAY_CYCLES;
                cdrom.cmd_state = CmdState::Resp1;
            }
            CmdState::Resp1 => {
                let cdrom = &mut system.cdrom;
                info!(" pause");
                cdrom.push_result_byte(cdrom.stat.0);
                cdrom.cmd_delay = match cdrom.mode.speed() {
                    Speed::Normal => CDROM_PAUSE_DELAY_CYCLES,
                    Speed::Double => CDROM_PAUSE_2X_DELAY_CYCLES,
                };
                cdrom.cmd_state = CmdState::Resp2;
                // cdrom.stat.set_seek(false);
                // cdrom.stat.set_read(false);
                // cdrom.stat.set_play(false);

                Self::set_interrupt(system, 3);
            }
            CmdState::Resp2 => {
                cdrom.push_result_byte(cdrom.stat.0);
                cdrom.reset_read_state();
                Self::set_interrupt(system, 2);
                system.cdrom.finish_command();
            }
        }
    }
    // pub fn cmd_pause(&mut self) -> CommandResponse {
    //     if !self.parameters.is_empty() {
    //         return error_response(&self.stat, 0x20, "pause doesn't takes parameters");
    //     }
    //
    //     let current = self.stat.clone();
    //     self.stat.set_read(false);
    //     CommandResponse::new()
    //         .int3([current.0], AVG_1ST_RESP_GENERIC)
    //         .int2([self.stat.0], AVG_1ST_RESP_GENERIC + AVG_2ND_RESP_PAUSE)
    // }

    pub fn cmd_getid(system: &mut System) {
        let cdrom = &mut system.cdrom;
        match cdrom.cmd_state {
            CmdState::RecvCmd => {
                cdrom.cmd_delay = CDROM_AVG_DELAY_CYCLES;
                cdrom.cmd_state = CmdState::Resp1;
            }
            CmdState::Resp1 => {
                let cdrom = &mut system.cdrom;
                cdrom.cmd_delay = CDROM_AVG_DELAY_CYCLES;
                info!("getid");
                cdrom.push_result_byte(cdrom.stat.0);
                Self::set_interrupt(system, 3);
                system.cdrom.cmd_state = CmdState::Resp2;
            }
            CmdState::Resp2 => {
                if cdrom.disk.is_some() {
                    cdrom.push_result_slice(&CDROM_GETID_LICENSED);
                    Self::set_interrupt(system, 2);
                } else {
                    cdrom.push_result_slice(&CDROM_GETID_NODISK);
                    Self::set_interrupt(system, 5);
                }
                system.cdrom.finish_command();
            }
        }
    }
    // pub fn cmd_getid(&mut self) -> CommandResponse {
    //     if !self.parameters.is_empty() {
    //         return error_response(&self.stat, 0x20, "get id takes no params");
    //     }
    //     println!("CDROM get id");
    //     if self.disk.is_none() {
    //         CommandResponse::new()
    //             .int3([self.stat.0], AVG_1ST_RESP_GENERIC)
    //             .int5([0x8, 0x40], 0x4A00)
    //         // self.pending_interrupt = Some((0x4A00, 0x5, data, 8)); // it works!!!! (no-cd)
    //     } else {
    //         CommandResponse::new()
    //             .int3([self.stat.0], AVG_1ST_RESP_GENERIC)
    //             .int2(
    //                 [0x02, 0x00, 0x20, 0x00, b'S', b'C', b'E', b'A'],
    //                 AVG_1ST_RESP_GENERIC + AVG_2ND_RESP_GET_ID,
    //             )
    //     }
    // self.set_int(3);
    // self.push_status();
    // then we need to schedule response...
    // let mut data = [0;16];
    // data[0] = 0x8;
    // data[1] = 0x40;
    // self.pending_interrupt = Some((0x4A00, 0x5, data, 8)); // it works!!!! (no-cd)

    // let  data = [0x02u8,0x00, 0x20,0x00, 0x53,0x43,0x45,0x41,0,0,0,0,0,0,0,0]; // na
    // let  data = [0x02u8,0x00, 0x20,0x00, 0x53,0x43,0x45,0x45,0,0,0,0,0,0,0,0]; //eu
    //
    // self.pending_interrupt = Some((0x4A00, 0x3, data, 8));
    // }

    pub fn cmd_init(system: &mut System) {
        let cdrom = &mut system.cdrom;
        match cdrom.cmd_state {
            CmdState::RecvCmd => {
                cdrom.cmd_delay = CDROM_INIT_DELAY_CYCLES;
                cdrom.cmd_state = CmdState::Resp1;
            }
            CmdState::Resp1 => {
                info!("cmd_init");
                cdrom.push_result_byte(cdrom.stat.0);
                cdrom.cmd_delay = CDROM_INIT_DELAY_CYCLES;
                cdrom.cmd_state = CmdState::Resp2;
                Self::set_interrupt(system, 3);
            }
            CmdState::Resp2 => {
                cdrom.stat.set_spindle_motor(true);
                cdrom.mode.0 = 0x20;
                cdrom.reset_read_state();
                cdrom.push_result_byte(cdrom.stat.0);
                Self::set_interrupt(system, 2);
                system.cdrom.finish_command();
            }
        }
    }
    pub fn cmd_readtoc(system: &mut System) {
        let cdrom = &mut system.cdrom;
        match cdrom.cmd_state {
            CmdState::RecvCmd => {
                cdrom.cmd_delay = CDROM_INIT_DELAY_CYCLES;
                cdrom.cmd_state = CmdState::Resp1;
            }
            CmdState::Resp1 => {
                info!("cmd_readtoc");
                cdrom.push_result_byte(cdrom.stat.0);
                cdrom.cmd_delay = 5 * CDROM_INIT_DELAY_CYCLES;
                cdrom.cmd_state = CmdState::Resp2;
                Self::set_interrupt(system, 3);
            }
            CmdState::Resp2 => {
                cdrom.push_result_byte(cdrom.stat.0);
                Self::set_interrupt(system, 2);
                system.cdrom.finish_command();
            }
        }
    }
    // pub fn cmd_init(&mut self) -> CommandResponse {
    //     if !self.parameters.is_empty() {
    //         return error_response(&self.stat, 0x20, "init takes no params");
    //     }
    //     // Sets mode=20h, activates drive motor, Standby, abort all commands.
    //     self.mode.0 = 0x20;
    //
    //     if let Some(disk) = self.disk.as_mut() {
    //         disk.reset_read_head();
    //     }
    //
    //     // reset read head?
    //
    //     let old_status = self.stat.clone();
    //     self.stat.set_spindle_motor(true);
    //     CommandResponse::new()
    //         .int3([old_status.0], AVG_1ST_RESP_GENERIC)
    //         .int2([self.stat.0], AVG_1ST_RESP_GENERIC + AVG_2ND_RESP_SEEKL)
    // }
    //
    pub fn cmd_gettn(system: &mut System) {
        let cdrom = &mut system.cdrom;
        // cdrom.cmd_delay = CDROM_AVG_DELAY_CYCLES;
        let Some(disk) = cdrom.disk.as_ref() else {
            cdrom.push_error(DriveError::CannotRespond);
            warn!("gettn while no disk");
            Self::set_interrupt(system, 5);
            system.cdrom.finish_command();
            return;
        };
        let first_track = to_bcd(disk.first_track_id()).expect("valid bcd");
        let last_track = to_bcd(disk.last_track_id()).expect("valid bcd");
        cdrom.push_result_byte(cdrom.stat.0);
        cdrom.push_result_byte(first_track);
        cdrom.push_result_byte(last_track);
        info!("gettn, first: {}, last: {}", first_track, last_track);
        Self::set_interrupt(system, 3);
        system.cdrom.finish_command();
    }
    // pub fn cmd_gettn(&mut self) -> CommandResponse {
    //     // int3 bcd
    //     if !self.parameters.is_empty() {
    //         return error_response(&self.stat, 0x20, "gettn takes no params");
    //     }
    //     let disk = self.disk.as_ref().expect("gettn inserted disk");
    //
    //     let first_track = to_bcd(disk.first_track_id()).expect("valid bcd");
    //     let last_track = to_bcd(disk.last_track_id()).expect("valid bcd");
    //     CommandResponse::new().int3([self.stat.0, first_track, last_track], AVG_1ST_RESP_INIT)
    // }
    // pub fn cmd_gettd(&mut self) -> CommandResponse {
    //     // int3 bcd
    //     if self.parameters.len() != 1 {
    //         return error_response(&self.stat, 0x20, "gettd takes 1 param");
    //     }
    //     let disk = self.disk.as_ref().expect("gettd inserted disk");
    //     let last_track = disk.last_track_id();
    //
    //     let Some(track) = from_bcd(self.parameters[0]).filter(|&x| x <= last_track) else {
    //         return error_response(&self.stat, 0x10, "gettd wrong track bcd");
    //     };
    //
    //     let (mm, ss, _) = if track != 0 {
    //         disk.track_mm_ss_ff(track)
    //     } else {
    //         disk.last_track_end()
    //     };
    //     // error_response(&self.status, 0x10, "gettd not impl")
    //     CommandResponse::new().int3(
    //         [
    //             self.stat.0,
    //             to_bcd(mm).expect("bcd"),
    //             to_bcd(ss).expect("bcd"),
    //         ],
    //         AVG_1ST_RESP_INIT,
    //     )
    //     // unimplemented!()
    // }

    pub fn cmd_gettd(system: &mut System) {
        let cdrom = &mut system.cdrom;
        match cdrom.cmd_state {
            CmdState::RecvCmd => {
                cdrom.cmd_delay = CDROM_AVG_DELAY_CYCLES;
                cdrom.cmd_state = CmdState::Resp1;
            }
            CmdState::Resp1 => {
                let track_num = from_bcd(cdrom.cmd_params.pop().unwrap_or(0)).unwrap_or(0);
                info!("get_td (track_num: {})", track_num);
                let Some(disk) = cdrom.disk.as_ref() else {
                    cdrom.push_error(DriveError::CannotRespond);
                    warn!("gettd while no disk");
                    Self::set_interrupt(system, 5);
                    system.cdrom.finish_command();
                    return;
                };

                let Some(track) = disk.get_track_by_number(track_num) else {
                    cdrom.push_error(DriveError::InvalidParameter);
                    warn!("gettd invalid track number: {}", track_num);
                    Self::set_interrupt(system, 5);
                    system.cdrom.finish_command();
                    return;
                };

                let (mm, ss, _) = if track_num != 0 {
                    let start = track.start_sector;
                    mm_ss_ff(start)
                } else {
                    disk.last_track_end()
                };

                info!("get_td reporting mm: {} ss:{}", mm, ss);
                cdrom.push_result_byte(cdrom.stat.0);
                cdrom.push_result_byte(to_bcd(mm).expect("ok"));
                cdrom.push_result_byte(to_bcd(ss).expect("ok"));

                Self::set_interrupt(system, 3);
                system.cdrom.finish_command();
            }
            _ => unreachable!(),
        }
    }

    pub fn cmd_stop(system: &mut System) {
        let cdrom = &mut system.cdrom;
        match cdrom.cmd_state {
            CmdState::RecvCmd => {
                cdrom.cmd_delay = CDROM_AVG_DELAY_CYCLES;
                cdrom.cmd_state = CmdState::Resp1;
            }
            CmdState::Resp1 => {
                info!("cmd_stop");
                cdrom.push_result_byte(cdrom.stat.0);
                cdrom.stat.set_read(false);
                cdrom.stat.set_play(false);
                cdrom.audio_buffer.clear();
                cdrom.cmd_delay = CDROM_AVG_DELAY_CYCLES;
                Self::set_interrupt(system, 3);
                system.cdrom.cmd_state = CmdState::Resp2;
            }
            CmdState::Resp2 => {
                cdrom.stat.set_spindle_motor(false);
                cdrom.push_result_byte(cdrom.stat.0);
                Self::set_interrupt(system, 2);
                system.cdrom.finish_command();
            }
        }
    }
    // pub fn cmd_stop(&mut self) -> CommandResponse {
    //     // int3 bcd
    //     println!("cdrom stop");
    //     if !self.parameters.is_empty() {
    //         return error_response(&self.stat, 0x20, "gettn takes no params");
    //     }
    //
    //     if let Some(disk) = self.disk.as_mut() {
    //         disk.reset_read_head();
    //     }
    //
    //     self.stat.set_read(false);
    //     let first_status = self.stat.clone();
    //     self.stat.set_spindle_motor(false);
    //
    //     let delay = match self.mode.speed() {
    //         Speed::Normal => 0x0D3_8ACA,
    //         Speed::Double => 0x18A_6076,
    //     };
    //     CommandResponse::new()
    //         .int3([first_status.0], AVG_1ST_RESP_INIT)
    //         .int2([self.stat.0], delay)
    // }

    pub fn read_sector_data<T: Addressable>(&mut self) -> T {
        let mut bytes = [0_u8; 4];
        (0..T::width() as usize).for_each(|i| {
            bytes[i] = self.pop_from_data_buffer();
        });

        T::from_u32(u32::from_le_bytes(bytes))
    }

    pub fn consume_result_byte(&mut self) -> u8 {
        if self.results.len() > 0 {
            // self.results.pop().expect("ok");
            self.results.remove(0)
        } else {
            warn!("read from empty result fifo");
            0
        }
    }

    pub fn pop_from_data_buffer(&mut self) -> u8 {
        let data = self.data_buffer.pop_front().unwrap_or_else(|| {
            warn!("pop from empty buffer");
            0
        });
        // if self.data_buffer.is_empty() {
        // self.addr.set_data_request(false);
        // self.hsts.set_result_read_ready(false);
        // }
        data
    }

    pub fn reset_read_state(&mut self) {
        self.read_state = ReadState::Idle;
        self.read_delay = 0;
        self.audio_buffer.clear();
        self.data_buffer.clear();
        self.data_pos = 0;
        self.last_sector_header = [0; 8];
        self.stat.set_seek(false);
        self.stat.set_read(false);
        self.stat.set_play(false);
        self.stat.set_seek_error(false);
        self.stat.set_error(false);
    }

    pub fn begin_playing(&mut self) {
        self.read_state = ReadState::Playing;
        if self.seekloc.is_some() {
            self.stat.set_seek(true);
            self.read_delay = CDROM_SEEKL_DELAY_CYCLES;
        } else {
            self.stat.set_play(true);
            self.read_delay = CDROM_READ_DELAY_CYCLES;
        }
    }
    pub fn begin_reading(&mut self) {
        self.read_state = ReadState::Reading;
        if self.mode.xa_adpcm() {
            self.xa.begin_at(
                self.seekloc
                    .unwrap_or(self.disk.as_ref().unwrap().read_head),
            );
        }
        if self.seekloc.is_some() {
            self.stat.set_seek(true);
            self.read_delay = CDROM_SEEKL_DELAY_CYCLES;
        } else {
            self.stat.set_read(true);
            self.read_delay = match self.mode.speed() {
                Speed::Normal => CDROM_READ_DELAY_CYCLES,
                Speed::Double => CDROM_READ_2X_DELAY_CYCLES,
            };
        }
    }

    pub fn tick(system: &mut System, num_cycles: u64) {
        let cdrom = &mut system.cdrom;
        if cdrom.irq_pending.ints() != 0 {
            return;
        }
        if cdrom.cmd_delay > 0 {
            cdrom.cmd_delay = cdrom.cmd_delay.saturating_sub(num_cycles as u32);
            if cdrom.cmd_delay == 0 {
                Self::step_command(system);
            }
        } else if cdrom.read_delay > 0 {
            cdrom.read_delay = cdrom.read_delay.saturating_sub(num_cycles as u32);
            if cdrom.read_delay == 0 {
                match cdrom.read_state {
                    ReadState::Idle => unreachable!(),
                    ReadState::Reading => Self::step_reading(system),
                    ReadState::Playing => Self::step_playing(system),
                }
            }
        }
    }

    // TODO: limit buffer to 1 sec
    pub fn push_to_audio_buffer(&mut self, data: &[u8]) {
        let samples: Vec<i16> = data
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect();
        let samples: Vec<[i16; 2]> = samples.chunks_exact(2).map(|c| [c[0], c[1]]).collect();
        self.audio_buffer.extend(samples);
    }

    pub fn apply_volume(&self, sample: [i16; 2]) -> [i16; 2] {
        let l = sample[0] as i32;
        let r = sample[1] as i32;
        let out_l = (l * self.volume.l2l_volume as i32 + r * self.volume.r2l_volume as i32) >> 7;
        let out_r = (r * self.volume.r2r_volume as i32 + l * self.volume.l2r_volume as i32) >> 7;
        [
            out_l.clamp(-0x8000, 0x7fff) as i16,
            out_r.clamp(-0x8000, 0x7fff) as i16,
        ]
    }

    pub fn consume_audio_sample(&mut self) -> [i16; 2] {
        if self.read_state == ReadState::Playing && self.mode.cdda() {
            // let sample = self.audio_buffer.pop_front().unwrap_or(self.last_sample);
            let sample = self.audio_buffer.pop_back().unwrap_or(self.last_sample);
            if self.mute {
                return [0, 0];
            }
            self.last_sample = sample;
            return self.apply_volume(sample);
        }

        if self.read_state == ReadState::Reading && self.mode.xa_adpcm() {
            let sample = self.xa.consume_sample(self.disk.as_mut().unwrap());
            if self.mute {
                return [0, 0];
            }
            return self.apply_volume(sample);
        }
        return [0, 0];
    }

    fn step_reading(system: &mut System) {
        let cdrom = &mut system.cdrom;
        if let Some(loc) = cdrom.seekloc.take() {
            cdrom.disk.as_mut().unwrap().seek(loc);
            cdrom.stat.set_seek(false);
            cdrom.read_delay = match cdrom.mode.speed() {
                Speed::Normal => CDROM_READ_DELAY_CYCLES,
                Speed::Double => CDROM_READ_2X_DELAY_CYCLES,
            };
        } else {
            let disk = cdrom.disk.as_mut().unwrap();
            if !disk.is_at_valid_location() {
                warn!("play/read failed: invalid disc location");
                cdrom.stat.set_spindle_motor(false);
                cdrom.push_error(DriveError::SeekFailed);
                cdrom.reset_read_state();
                return;
            }
            cdrom.stat.set_read(true);
            cdrom.results.clear();

            let sector = disk.advance_sector();
            let Some(sector) = sector else {
                warn!("Seek failed");
                system.cdrom.push_error(DriveError::SeekFailed);
                Self::set_interrupt(system, 5);
                system.cdrom.finish_command();
                return;
            };

            cdrom.last_sector_header.copy_from_slice(&sector[12..20]);
            cdrom.read_delay = match cdrom.mode.speed() {
                Speed::Normal => CDROM_READ_DELAY_CYCLES,
                Speed::Double => CDROM_READ_2X_DELAY_CYCLES,
            };

            if cdrom.xa.is_xa_audio_sector(&sector) {
                // cdrom.process_xa_audio_sector(&sector);
                return;
            }
            let mut sector_data = VecDeque::from(sector);
            match cdrom.mode.sector_size() {
                SectorSize::DataOnly => {
                    sector_data.drain(0x818..);
                    sector_data.drain(..0x18);
                }
                SectorSize::WholeSectorExceptSyncBytes => {
                    sector_data.drain(..0xC);
                }
            }
            cdrom.data_buffer = sector_data;
            cdrom.data_pos = 0;
            cdrom.push_result_byte(cdrom.stat.0);
            Self::set_interrupt(system, 1);
        }
    }
    fn step_playing(system: &mut System) {
        let cdrom = &mut system.cdrom;
        if let Some(loc) = cdrom.seekloc.take() {
            cdrom.disk.as_mut().unwrap().seek(loc);
            cdrom.stat.set_seek(false);
            cdrom.read_delay = CDROM_READ_DELAY_CYCLES;
        } else {
            if !cdrom.disk.as_ref().unwrap().is_at_valid_location() {
                warn!("play/read failed: invalid disc location");
                cdrom.stat.set_spindle_motor(false);
                cdrom.push_error(DriveError::SeekFailed);
                cdrom.reset_read_state();
                return;
            }

            if cdrom.mode.auto_pause() && cdrom.disk.as_ref().unwrap().is_at_end_of_a_track() {
                info!("auto pause!");
                cdrom.push_result_byte(cdrom.stat.0);
                cdrom.reset_read_state();
                Self::set_interrupt(system, 4);
                return;
            }

            cdrom.stat.set_play(true);
            let sector = cdrom.disk.as_mut().unwrap().advance_sector();
            let Some(sector) = sector else {
                system.cdrom.push_error(DriveError::SeekFailed);
                Self::set_interrupt(system, 5);
                system.cdrom.finish_command();
                return;
            };
            cdrom.push_to_audio_buffer(&sector);
            // let samples: Vec<i16> = bytemuck::cast_vec(sector);
            cdrom.read_delay = CDROM_READ_DELAY_CYCLES;

            if cdrom.mode.play_report() {
                Self::push_play_report(system);
            }
        }
    }
    fn push_play_report(system: &mut System) {
        let cdrom = &mut system.cdrom;
        let disk = cdrom.disk.as_ref().unwrap();
        let (mm, ss, ff) = mm_ss_ff(disk.read_head);
        if ff % 10 != 0 {
            return;
        }
        let abs_pos = disk.read_head;
        let track = disk.current_track();

        let in_pregap = abs_pos < track.start_sector; // TODO: wrong! track 1 lba is 0
        let track_index = if in_pregap { 0 } else { 1 };
        let rel_pos = abs_pos
            // .saturating_sub(2 * 75 * SECTOR_SIZE)
            .saturating_sub(track.start_sector);

        let (rel_mm, rel_ss, rel_ff) = mm_ss_ff(rel_pos);

        cdrom.results.clear();
        cdrom.push_result_byte(cdrom.stat.0);
        cdrom.push_result_byte(to_bcd(track.id).expect("ok"));
        cdrom.push_result_byte(to_bcd(track_index).expect("ok"));

        if (ff / 10) % 2 == 0 {
            cdrom.push_result_byte(to_bcd(mm).expect("ok"));
            cdrom.push_result_byte(to_bcd(ss).expect("ok"));
            cdrom.push_result_byte(to_bcd(ff).expect("ok"));
        } else {
            cdrom.push_result_byte(to_bcd(rel_mm).expect("ok"));
            cdrom.push_result_byte(to_bcd(rel_ss).expect("ok"));
            cdrom.push_result_byte(to_bcd(rel_ff).expect("ok"));
        }

        // TODO: peak values
        cdrom.push_result_byte(0);
        cdrom.push_result_byte(0);
        Self::set_interrupt(system, 1);
    }

    /*
    fn is_xa_audio_sector(&self, sector: &Vec<u8>) -> bool {
        if !self.mode.xa_adpcm() {
            return false;
        }
        if sector.len() != 2352 {
            return false;
        }
        if sector[0xF] != 2 {
            return false;
        }
        let file = sector[0x10];
        let channel = sector[0x11];
        let submode = sector[0x12];

        // let is_realtime_audio = (submode & 0x44) == 0x44;
        let is_form2 = submode & (1 << 5) != 0;
        let is_audio = submode & (1 << 2) != 0;
        let is_realtime = submode & (1 << 6) != 0;
        if !is_form2 {
            return false;
        }
        if !is_realtime || !is_audio {
            return false;
        }
        if self.mode.xa_filter() {
            if file != self.filter_file || channel != self.filter_channel {
                return false;
            }
        }
        return true;
    }
    fn process_xa_audio_sector(&mut self, sector: &Vec<u8>) {
        let audio_header = cdxa::AudioHeader(sector[0x13]);

        let audio_samples = match (audio_header.channel(), audio_header.sample_rate()) {
            (cdxa::Channel::Mono, cdxa::SampleRate::R37800) => decode_audio_sector::<false>(
                &sector,
                &mut self.adpcm_history,
                &mut self.high_res_resamplers,
            ),
            (cdxa::Channel::Mono, cdxa::SampleRate::R18900) => decode_audio_sector::<false>(
                &sector,
                &mut self.adpcm_history,
                &mut self.low_res_resamplers,
            ),
            (cdxa::Channel::Mono, cdxa::SampleRate::Reserved) => {
                warn!("adpcm reserved channel not impl.");
                vec![]
            },
            (cdxa::Channel::Stereo, cdxa::SampleRate::R37800) => decode_audio_sector::<true>(
                &sector,
                &mut self.adpcm_history,
                &mut self.high_res_resamplers,
            ),
            (cdxa::Channel::Stereo, cdxa::SampleRate::R18900) => decode_audio_sector::<true>(
                &sector,
                &mut self.adpcm_history,
                &mut self.low_res_resamplers,
            ),
            (cdxa::Channel::Stereo, cdxa::SampleRate::Reserved) => {
                warn!("adpcm reserved channel not impl.");
                vec![]
            },
            (cdxa::Channel::Reserved, cdxa::SampleRate::R37800) => {
                warn!("adpcm reserved channel not impl.");
                vec![]
            },
            (cdxa::Channel::Reserved, cdxa::SampleRate::R18900) => {
                warn!("adpcm reserved channel not impl.");
                vec![]
            },
            (cdxa::Channel::Reserved, cdxa::SampleRate::Reserved) => {
                warn!("adpcm reserved channel not impl.");
                vec![]
            },
        };
        self.audio_buffer.extend(audio_samples);
    }*/
    /*
        pub fn process_sector(&mut self, sector: Vec<u8>) -> bool {
            if self.stat.playing() {
                assert!(self.mode.cdda());
                self.push_to_audio_buffer(&sector);
                return true;
            }

            let sector_mode = sector[0xF];
            let file = sector[0x10];
            let channel = sector[0x11];
            let submode = sector[0x12];
            let is_realtime_audio = (submode & 0x44) == 0x44;
             let is_form2 = submode & (1 << 5) != 0;
            let mode = &self.mode;

            if sector_mode == 2 {
                if (self.mode.xa_filter()
                    && (file != self.filter_file || channel != self.filter_channel))
                    || (self.mode.xa_filter() && !is_realtime_audio)
                {
                    // is data
                } else {
                    if self.mode.xa_adpcm() && is_realtime_audio {
                        let audio_header = cdxa::AudioHeader(sector[0x13]);

                        let audio_samples = match (audio_header.channel(), audio_header.sample_rate()) {
                            (cdxa::Channel::Mono, cdxa::SampleRate::R37800) => {
                                decode_audio_sector::<false>(
                                    &sector,
                                    &mut self.adpcm_history,
                                    &mut self.high_res_resamplers,
                                )
                            }
                            (cdxa::Channel::Mono, cdxa::SampleRate::R18900) => {
                                decode_audio_sector::<false>(
                                    &sector,
                                    &mut self.adpcm_history,
                                    &mut self.low_res_resamplers,
                                )
                            }
                            (cdxa::Channel::Mono, cdxa::SampleRate::Reserved) => unimplemented!(),
                            (cdxa::Channel::Stereo, cdxa::SampleRate::R37800) => {
                                decode_audio_sector::<true>(
                                    &sector,
                                    &mut self.adpcm_history,
                                    &mut self.high_res_resamplers,
                                )
                            }
                            (cdxa::Channel::Stereo, cdxa::SampleRate::R18900) => {
                                decode_audio_sector::<true>(
                                    &sector,
                                    &mut self.adpcm_history,
                                    &mut self.low_res_resamplers,
                                )
                            }
                            (cdxa::Channel::Stereo, cdxa::SampleRate::Reserved) => todo!(),
                            (cdxa::Channel::Reserved, cdxa::SampleRate::R37800) => unimplemented!(),
                            (cdxa::Channel::Reserved, cdxa::SampleRate::R18900) => unimplemented!(),
                            (cdxa::Channel::Reserved, cdxa::SampleRate::Reserved) => unimplemented!(),
                        };
                        self.audio_buffer.extend(audio_samples);
                        return true;
                    }
                }

                // if self.mode.xa_filter() && is_realtime_audio {
                //     return false;
                // }
            }

            let mut sector_data = VecDeque::from(sector);
            match mode.sector_size() {
                SectorSize::DataOnly => {
                    sector_data.drain(0x818..);
                    sector_data.drain(..0x18);
                }
                SectorSize::WholeSectorExceptSyncBytes => {
                    sector_data.drain(..0xC);
                }
            }
            self.data_buffer = sector_data;
            self.addr.set_data_request(true);
            false
        }
    */
    // pub fn tick(system: &mut System) {
    //     if   (system.cdrom.hintmsk.enint() & system.cdrom.hinsts.intsts() != 0)
    //       || (system.cdrom.hintmsk.enbfwrdy() & system.cdrom.hinsts.bfwrdy())
    //       || (system.cdrom.hintmsk.enbfempt() & system.cdrom.hinsts.bfempt()) {
    //         system.irqctl.status.set_cdrom(true);
    //     }
    //     if let Some((cycles, irq, data, len)) = system.cdrom.pending_interrupt {
    //         system.scheduler.schedule(crate::scheduler::Event::CDRom(irq, data, len), cycles, None); // TODO: ????
    //         system.cdrom.pending_interrupt = None;
    //     }
    // }
    /*
    pub fn process_response(system: &mut System, response: ResponseType) {
        let cdrom = &mut system.cdrom;

        let irq = u8::from(&response);
        cdrom.results.clear();

        match response {
            ResponseType::INT5(xs) => cdrom.results.extend(xs),
            ResponseType::INT2(xs) => cdrom.results.extend(xs),
            ResponseType::INT3(xs) => cdrom.results.extend(xs),
            ResponseType::INT1 => {
                // assert disk is inserted..
                let sector = cdrom
                    .disk
                    .as_mut()
                    .expect("int1 disk present")
                    .advance_sector();
                let is_audio = cdrom.process_sector(sector);

                if is_audio {
                    return;
                }
                // advance sector and process audio if available
                // if sector is not audio
                cdrom.results.push(cdrom.stat.0);
            }
        };

        cdrom.hinsts.set_intsts(irq);
        cdrom.addr.set_result_read_ready(true);
        if cdrom.hintmsk.enint() & cdrom.hinsts.intsts() != 0 {
            system.irqctl.status.set_cdrom(true);
        }

        // system.cdrom.hinsts.set_intsts(irq);
        // system.cdrom.response_idx = n;
        // system.cdrom.response_read_idx = 0; // TODO: clear ready bit...
        // system.cdrom.response_buffer.copy_from_slice(&response);
        // system.cdrom.hsts.set_result_read_ready(true);
        //
    }*/
}
*/
// 0-1 RA       Current register bank (R/W)
// 2   ADPBUSY  ADPCM busy            (R, 1=playing XA-ADPCM)
// 3   PRMEMPT  Parameter empty       (R, 1=parameter FIFO empty)
// 4   PRMWRDY  Parameter write ready (R, 1=parameter FIFO not full)
// 5   RSLRRDY  Result read ready     (R, 1=result FIFO not empty)
// 6   DRQSTS   Data request          (R, 1=one or more RDDATA reads or WRDATA writes pending)
// 7   BUSYSTS  Busy status           (R, 1=HC05 busy acknowledging command)
bitfield::bitfield! {
    #[derive(Default, Serialize, Deserialize, Clone)]
    pub struct AddressReg(u8);
    current_bank, set_current_bank: 1,0;
    _, set_adpcm_busy: 2;
    _, set_param_empty: 3;
    _, set_param_write_ready: 4;
    _, set_result_read_ready: 5;
    _, set_data_request: 6;
    _, set_busy_status: 7;
}

proc_bitfield::bitfield! {
    #[derive(Default, Serialize, Deserialize)]
    pub struct ADPCTL(pub u8) : {
        pub adpmute: bool @ 0,
        pub chngatv: bool @ 5,
    }
}

// 0-2 CLRINT     Acknowledge HC05 interrupt "flags" (0=no change, 1=clear)
// 3   CLRBFEMPT  Acknowledge BFEMPT                 (0=no change, 1=clear)
// 4   CLRBFWRDY  Acknowledge BFWRDY                 (0=no change, 1=clear)
// 5   SMADPCLR   Clear sound map XA-ADPCM buffer    (0=no change, 1=clear/stop playback)
// 6   CLRPRM     Clear parameter FIFO               (0=no change, 1=clear)
// 7   CHPRST     Reset decoder chip                 (0=no change, 1=reset)
bitfield::bitfield! {
    #[derive(Default, Serialize, Deserialize)]
    pub struct HCLRCTL(u8);
    clrint, _: 2,0;
    clrbfempt, _: 3;
    clrbfwrdy, _: 4;
    smadpclr, _: 5;
    clrprm, _: 6;
    chprst, _: 7;
}

// 0-2 ENINT    Enable IRQ on respective INTSTS bits
// 3   ENBFEMPT Enable IRQ on BFEMPT
// 4   ENBFWRDY Enable IRQ on BFWRDY
// 5-7 -        Reserved (should be 0 when written, always 1 when read)
bitfield::bitfield! {
    #[derive(Default, Serialize, Deserialize)]
    pub struct HINTMSK(u8);
    enint, _: 2,0;
    enbfempt, _: 3;
    enbfwrdy, _: 4;
    _, set_reserved: 7,5;
}

// 7  Play          Playing CD-DA         ;\only ONE of these bits can be set
// 6  Seek          Seeking               ; at a time (ie. Read/Play won't get
// 5  Read          Reading data sectors  ;/set until after Seek completion)
// 4  ShellOpen     Once shell open (0=Closed, 1=Is/was Open)
// 3  IdError       (0=Okay, 1=GetID denied) (also set when Setmode.Bit4=1)
// 2  SeekError     (0=Okay, 1=Seek error)     (followed by Error Byte)
// 1  Spindle Motor (0=Motor off, or in spin-up phase, 1=Motor on)
// 0  Error         Invalid Command/parameters (followed by Error Byte)
bitfield::bitfield! {
    #[derive(Default, Clone, Copy, Serialize, Deserialize)]
    pub struct StatusReg(u8);
    impl Debug;
    playing, set_play: 7;
    _, set_seek: 6;
    _, set_read: 5;
    _, set_shell_open: 4;
    _, set_id_error: 3;
    _, set_seek_error: 2;
    spindle_motor, set_spindle_motor: 1;
    _, set_error: 0;
}

impl StatusReg {}

bitfield::bitfield! {
    #[derive(Default, Serialize, Deserialize)]
    pub struct HINTSTS(u8);
    intsts, set_intsts: 2,0;
    bfempt, set_bfempt: 3;
    bfwrdy, set_bfwrdy: 4;
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum Speed {
    Normal = 0,
    Double = 1,
}

impl From<u8> for Speed {
    fn from(value: u8) -> Self {
        match value {
            0 => Speed::Normal,
            1 => Speed::Double,
            _ => unreachable!("speed could be 0/1"),
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum SectorSize {
    DataOnly = 0,
    WholeSectorExceptSyncBytes = 1,
}

impl From<u8> for SectorSize {
    fn from(value: u8) -> Self {
        match value {
            0 => SectorSize::DataOnly,
            1 => SectorSize::WholeSectorExceptSyncBytes,
            _ => unreachable!("sector size could be 0/1"),
        }
    }
}

impl Speed {
    // fn transform<T>(self, value: T) -> T
    // where
    //     T: Div<u64, Output = T>,
    // {
    //     match self {
    //         Speed::Normal => value,
    //         Speed::Double => value / 2,
    //     }
    // }
}
// 7   Speed       (0=Normal speed, 1=Double speed)
// 6   XA-ADPCM    (0=Off, 1=Send XA-ADPCM sectors to SPU Audio Input)
// 5   Sector Size (0=800h=DataOnly, 1=924h=WholeSectorExceptSyncBytes)
// 4   Ignore Bit  (0=Normal, 1=Ignore Sector Size and Setloc position)
// 3   XA-Filter   (0=Off, 1=Process only XA-ADPCM sectors that match Setfilter)
// 2   Report      (0=Off, 1=Enable Report-Interrupts for Audio Play)
// 1   AutoPause   (0=Off, 1=Auto Pause upon End of Track) ;for Audio Play
// 0   CDDA        (0=Off, 1=Allow to Read CD-DA Sectors; ignore missing EDC)
//
bitfield::bitfield! {
    #[derive(Default, Serialize, Deserialize)]
    pub struct ModeReg(u8);
    impl Debug;
    into Speed, speed, _: 7,7;
    xa_adpcm, _: 6;
    into SectorSize, sector_size, _: 5,5;
    ignore_bit, _: 4;
    xa_filter, _: 3;
    play_report, _: 2;
    auto_pause, _: 1;
    cdda, _: 0;
}

bitfield::bitfield! {
    #[derive(Default, Serialize, Deserialize)]
    pub struct RequestReg(u8);
    smen, _: 5;
    bfwr, _: 6;
    want_data, _: 7;//bfrd
}

bitfield::bitfield! {
    #[derive(Default, Serialize, Deserialize)]
    pub struct IrqMask(u8);
    int_enable, _: 2,0;
}

bitfield::bitfield! {
    #[derive(Default, Serialize, Deserialize)]
    pub struct IrqPending(u8);
    ints, _:  2,0;
}

bitfield::bitfield! {
    #[derive(Default, Serialize, Deserialize)]
    pub struct AckInterrupt(u8);
    int_clear, _:  2,0;
    xa_adpcm_clear, _: 5;
    param_clear, _: 6;
    chip_reset, _: 7;
}

const CDROM_AVG_DELAY_CYCLES: u32 = 65 * 768;
const CDROM_INIT_DELAY_CYCLES: u32 = 81_102/768 * 768;
const CDROM_SEEKL_DELAY_CYCLES: u32 = 450_000/768 * 768;
const CDROM_READ_DELAY_CYCLES: u32 = 588 * 768;//33_868_800 / 75;
const CDROM_READ_2X_DELAY_CYCLES: u32 = 294 * 768;//33_868_800 / 150;
const CDROM_PAUSE_DELAY_CYCLES: u32 = 588 * 768; //2_168_860;
const CDROM_PAUSE_2X_DELAY_CYCLES: u32 = 294 * 768; //1_097_107;
// const CDROM_SPINUP_DELAY_CYCLES: u32 = 33_868_800; // 1 second

const CDROM_GETID_NODISK: [u8; 8] = [0x08, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
const CDROM_GETID_REGION: u8 = b'A'; // A=America, I=Japan, E=Europe
const CDROM_GETID_LICENSED: [u8; 8] =
    [0x02, 0x00, 0x20, 0x00, b'S', b'C', b'E', CDROM_GETID_REGION];
const CDROM_DATE_VERSION: [u8; 4] = [0x94, 0x09, 0x19, 0xC0];
// const CDROM_DATE_VERSION: [u8; 4] = [0x94, 0x09, 0x19, 0xC0];

// pub const AVG_1ST_RESP_GENERIC: u64 = 0xC4E1;
// pub const AVG_1ST_RESP_INIT: u64 = 0x13CCE;

// pub const AVG_2ND_RESP_GET_ID: u64 = 0x4A00;
// pub const AVG_2ND_RESP_PAUSE: u64 = 0x0021_181C;
// pub const AVG_2ND_RESP_SEEKL: u64 = 0x6E1CD;

// pub const AVG_RATE_INT1: u64 = 0x6E1CD;

const fn from_bcd(val: u8) -> Option<u8> {
    let ones = val & 0xF;
    let tens = val >> 4;
    if tens <= 9 && ones <= 9 {
        Some(10 * tens + ones)
    } else {
        None
    }
}

const fn to_bcd(val: u8) -> Option<u8> {
    if val > 99 {
        return None;
    }

    let tens = val / 10;
    let ones = val % 10;

    Some((tens << 4) | ones)
}

/// Disc serial number
#[derive(serde::Serialize, serde::Deserialize, Copy, Clone, PartialEq, Eq)]
pub struct SerialNumber([u8; 10]);

impl SerialNumber {
    /// Extract a serial number from a standard PlayStation binary
    /// name of the form "aaaa_ddd.dd"
    fn from_bin_name(bin: &[u8]) -> Option<SerialNumber> {
        if bin.len() != 11 {
            return None;
            // panic!("wrong bin len, name: {}", String::from_utf8(bin.to_vec()).expect("ok"));
        }

        // Ridge Racer (NA) uses "SCUS-943.00"
        if bin[4] != b'_' && bin[4] != b'-' {
            // This will fail for the few "lightspan educational" discs since they have a serial
            // number looking like "LSP-123456". Those games are fairly obscure and some of them
            // seem to have weird and nonstandards SYSTEM.CNF anyway.
            return None;
        }

        let mut serial = [0u8; 10];

        fn to_upper(b: u8) -> u8 {
            if b.is_ascii_lowercase() {
                b - b'a' + b'A'
            } else {
                b
            }
        }

        serial[0] = to_upper(bin[0]);
        serial[1] = to_upper(bin[1]);
        serial[2] = to_upper(bin[2]);
        serial[3] = to_upper(bin[3]);
        serial[4] = b'-';
        serial[5] = bin[5];
        serial[6] = bin[6];
        serial[7] = bin[7];
        serial[8] = bin[9];
        serial[9] = bin[10];

        Some(SerialNumber(serial))
    }

    #[allow(dead_code)]
    pub fn region(&self) -> Option<Region> {
        match &self.0[0..4] {
            b"SCPS" | b"SLPS" | b"SLPM" | b"PAPX" => Some(Region::Japan),
            b"SCUS" | b"SLUS" | b"LSP-" => Some(Region::NorthAmerica),
            b"SCES" | b"SCED" | b"SLES" | b"SLED" => Some(Region::Europe),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    /// Japan (NTSC): SCEI
    Japan,
    /// North America (NTSC): SCEA
    NorthAmerica,
    /// Europe (PAL): SCEE
    Europe,
}

impl Region {
    pub fn get_video_standard(&self) -> VideoStandard {
        match self {
            Region::Japan => VideoStandard::NTSC,
            Region::NorthAmerica => VideoStandard::NTSC,
            Region::Europe => VideoStandard::PAL,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CmdState {
    RecvCmd,
    Resp1,
    Resp2,
}

// #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
// pub enum ReadState {
//     Idle,
//     Reading,
//     Playing,
// }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DriveError {
    // first response errors:
    InvalidParameter,
    WrongParameterCount,
    InvalidCommand,
    CannotRespond,
    // second response errors:
    SeekFailed,
    // async / unsolicited:
    DriveDoorOpened,
}

impl DriveError {
    pub fn code(&self) -> u8 {
        match self {
            DriveError::InvalidParameter => 0x10,
            DriveError::WrongParameterCount => 0x20,
            DriveError::InvalidCommand => 0x40,
            DriveError::CannotRespond => 0x80,
            DriveError::SeekFailed => 0x04,
            DriveError::DriveDoorOpened => 0x08,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VolumeReg {
    l2l_volume: u8,
    l2r_volume: u8,
    r2l_volume: u8,
    r2r_volume: u8,
}

/// Attempt to extract the serial number of the disc. All officially
/// licensed PlayStation game should have a serial number.
fn extract_serial_number(image: &mut CdCache) -> Option<SerialNumber> {
    let system_cnf = read_system_cnf(image);

    parse_serial_number_from_system_cnf(&system_cnf)
}

fn parse_serial_number_from_system_cnf(system_cnf: &[u8]) -> Option<SerialNumber> {
    // Now we need to parse the SYSTEM.CNF file to get the content of the "BOOT" line
    let mut boot_path = None;

    for line in system_cnf.split(|&b| b == b'\n' || b == b'\r') {
        let words: Vec<_> = line
            .split(|&b| b == b' ' || b == b'\t' || b == b'=')
            .filter(|w| !w.is_empty())
            .collect();

        if words.len() == 2 && words[0] == b"BOOT" {
            boot_path = Some(words[1]);
            break;
        }
    }

    let boot_path = match boot_path {
        Some(b) => b,
        None => {
            panic!("Couldn't find BOOT line in SYSTEM.CNF");
            // return Err(PsxError::NoSerialNumber);
        }
    };

    // boot_path should look like "cdrom:\FOO\BAR\...\aaaa_ddd.dd;1"
    //
    // Most (but not all) paths ends with a ";1", so get rid of it here
    let boot_path = boot_path.split(|&b| b == b';').next().unwrap();

    // boot_path should look like "cdrom:\FOO\BAR\...\aaaa_ddd.dd"
    let bin_name = boot_path
        .split(|&b| b == b':' || b == b'\\')
        .next_back()
        .unwrap();

    let serial = SerialNumber::from_bin_name(bin_name);

    serial
}

fn read_system_cnf(image: &mut CdCache) -> Vec<u8> {
    let dir = iso9660::open_image(image);

    let system_cnf = dir
        .entry_by_name(b"SYSTEM.CNF;1")
        .expect("system.cnf found");

    // SYSTEM.CNF should be a small text file, 1MB should be way more
    // than necessary
    let len = system_cnf.extent_len();

    if len > 1024 * 1024 {
        let desc = format!("SYSTEM.CNF is too big: {}B", len);
        panic!("bad disc format: {}", desc);
    }

    let system_cnf = system_cnf.read_file(image).expect("ok");

    // let text = String::from_utf8(system_cnf.clone()).expect("ok");
    // println!("system.cnf: \n{}", text);

    system_cnf
}

pub fn pos_to_sectors(mins: u8, secs: u8, sect: u8) -> u64 {
    ((mins as u64) * 75 * 60) + ((secs as u64) * 75) + (sect as u64)
}

// doesn't add pregap
pub fn mm_ss_ff(read_head: u64) -> (u8, u8, u8) {
    let sectors = read_head;
    let secs = sectors / 75;
    let sect = sectors % 75;
    let mins = secs / 60;
    let secs = secs % 60;
    (mins as u8, secs as u8, sect as u8)
}

// adds pregap
// pub fn sectors_to_pos(read_head: usize) -> (u8, u8, u8) {
//     mm_ss_ff(read_head + 2 * 75 * SECTOR_SIZE)
// }

// #[test]
// fn test_sector_to_pos() {
//     let zero = sectors_to_pos(0);
//     assert!(zero == (0, 2, 0))
// }
