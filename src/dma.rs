use std::{
    array,
    ops::{Index, IndexMut},
};

use crate::{
    scheduler::{Event, Scheduler}, system::{AccessWidth, Addressable, System},
};
use proc_bitfield::bits;
use serde::{Deserialize, Serialize};
#[derive(Serialize, Deserialize)]
pub struct Dma {
    control: DmaControlRegister,
    interrupt: DmaInterruptRegister,
    channels: [Channel; 7],
    pub cpu_wait_cycles: u64,
    global_next_active_cycles: u64,
    // channels_in_priority_order: [usize; 7],
}

impl IndexMut<Port> for Dma {
    fn index_mut(&mut self, index: Port) -> &mut Channel {
        &mut self.channels[index as usize]
    }
}

impl Index<Port> for Dma {
    type Output = Channel;

    fn index(&self, index: Port) -> &Channel {
        &self.channels[index as usize]
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DmaControlRegister {
    channel_priority: [u8; 7],
    channel_enabled: [bool; 7],
    channels_in_priority_order: [usize; 7],
}

impl DmaControlRegister {
    fn new() -> Self {
        // Control register value at power-on should be $07654321:
        //   Channel 0 has priority 1, channel 1 has priority 2, etc.
        //   All channels are disabled
        Self {
            channel_priority: array::from_fn(|i| (i + 1) as u8),
            channel_enabled: array::from_fn(|_| false),
            channels_in_priority_order: array::from_fn(|i| i),
        }
    }

    fn read(&self) -> u32 {
        let priority_bits = self
            .channel_priority
            .into_iter()
            .enumerate()
            .map(|(channel, priority)| u32::from(priority) << (4 * channel))
            .reduce(|a, b| a | b)
            .unwrap();

        let enabled_bits = self
            .channel_enabled
            .into_iter()
            .enumerate()
            .map(|(channel, enabled)| u32::from(enabled) << (3 + 4 * channel))
            .reduce(|a, b| a | b)
            .unwrap();

        priority_bits | enabled_bits
    }

    fn write(&mut self, value: u32) {
        self.channel_priority = array::from_fn(|i| ((value >> (4 * i)) & 7) as u8);

        self.channel_enabled = array::from_fn(|i| value >> (3 + 4 * i as u8) != 0);

        self.channels_in_priority_order.sort_by(|&a, &b| {
            self.channel_enabled[a]
                .cmp(&self.channel_enabled[b])
                .reverse()
                .then(self.channel_priority[a].cmp(&self.channel_priority[b]))
                .then(a.cmp(&b))
        });
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct DmaInterruptRegister {
    channel_irq_enabled: u8,
    irq_enabled: bool,
    channel_irq_pending: u8,
    force_irq: bool,
}

impl DmaInterruptRegister {
    fn pending(&self) -> bool {
        self.force_irq
            || (self.irq_enabled && (self.channel_irq_enabled & self.channel_irq_pending != 0))
    }

    fn read(&self) -> u32 {
        let irq_pending = self.pending();

        (u32::from(self.force_irq) << 15)
            | (u32::from(self.channel_irq_enabled) << 16)
            | (u32::from(self.irq_enabled) << 23)
            | (u32::from(self.channel_irq_pending) << 24)
            | (u32::from(irq_pending) << 31)
    }

    fn write(&mut self, value: u32) {
        self.force_irq = bits!(value, 15);

        let channel_irq_enabled = ((value >> 16) as u8) & 0x7F;
        self.channel_irq_enabled = channel_irq_enabled;
        self.irq_enabled = bits!(value, 23);

        let irq_pending_mask = ((value >> 24) as u8) & 0x7F;
        self.channel_irq_pending &= !irq_pending_mask & channel_irq_enabled;
    }
}

pub fn load<T: Addressable>(system: &mut System, offset: u32) -> T {
    // if T::width() != AccessWidth::Word {
    // println!("Unhandled {:?} DMA load", T::width())
    // }
    let align = offset & 3;
    let offset = offset & !3;
    let major = (offset & 0x70) >> 4;
    let minor = offset & 0xf;
    let r = match major {
        0..7 => {
            let channel = &system.dma[Port::from_index(major as u8)];
            match minor {
                0 => channel.start_address,
                4 => system.dma.read_channel_length(offset),
                8 => system.dma.read_channel_control(offset),
                _ => panic!("Unhandled DMA read at {:x} offset {major}.{minor}", offset),
            }
        }
        7 => match minor {
            0 => system.dma.control.read(),
            4 => system.dma.interrupt.read(),
            _ => panic!("Unhandled DMA read at {:x} offset {major}.{minor}", offset),
        },
        _ => panic!("Unhandled DMA read at {:x} offset", offset),
    };
    T::from_u32(r >> (align * 8))
}

pub fn store<T: Addressable>(system: &mut System, offset: u32, val: T) {
    if offset == 0x76 {

         write_interrupt(system, (val.as_u32() << 16) | (system.dma.interrupt.read() & 0xFFFF));
        return;
    }
    if T::width() != AccessWidth::Word {
        panic!("Unhandled {:?} DMA store, offset: {:X}", T::width(), offset)
    }
    // let align = offset & 3;
    let offs = offset & !3;
    // let value = val.as_u32();
    // let value = value << (align * 8);
    let major = (offset & 0x70) >> 4;
    let minor = offs & 0xf;
    match major {
        0..7 => {
            let port = Port::from_index(major as u8);
            let channel = &mut system.dma[port];
            match minor {
                0 => channel.start_address = val.as_u32(),
                4 => {
                    system.dma.write_channel_length(offset, val.as_u32());
                    // let block = channel.block_control();
                    // channel.set_block_control(val.as_u32())
                }
                8 => {

                    
                    let System { dma, scheduler, .. } = system;

                    dma.write_channel_control(offset, val.as_u32(), scheduler);

                    // let was_active = channel.ctrl.start();
                    // println!("0b{:b}", val.as_u32());
                    // let started = channel.ctrl.start();
                    // channel.ctrl.0 = val.as_u32();

                    // if !channel.ctrl.start() && started {
                    //     channel.ctrl.set_start(true);
                    // }
                    // channel.ctrl.set_pause(false);
                    // if major == 0 || major == 1 {
                    //     println!("channel ctrl, channel: {}, ctrl: {:?}", major, channel.ctrl);
                    // }
                    // let is_active = channel.ctrl.start();
                    // if was_active & !is_active {
                    //     channel.ctrl.set_start(true);
                    // }

                    // if port == Port::MdecIn {
                    //     if channel.ctrl.start() {
                    //         println!("request mdecin");
                    //     } else {
                    //         println!("stop mdecin");
                    //     }
                    // }
                    //
                    // if port == Port::MdecOut {
                    //     if channel.ctrl.start() {
                    //         println!("request mdecout");
                    //     } else {
                    //         println!("stop mdecout");
                    //     }
                    // }

                    // if channel.ctrl.start() {
                    //     system
                    //         .scheduler
                    //         .min_or_push(Event::Dma, system.scheduler.cycle);
                    // }
                    // maybe_schedule_process_dma(system);
                    //set_channel_control(system, port, value),
                }
                _ => panic!("Unhandled DMA write at {:x} offset", offset),
            }
            // if channel.active() { Some(port) } else { None }
        }
        7 => {
            match minor {
                0 => {
                    system.dma.control.write(val.as_u32());
                    maybe_schedule_process_dma(system);
                }
                4 => {
                    write_interrupt(system, val.as_u32());
                    // let mut new_dicr = InterruptReg(partial_write(system.dma.dicr.0, offset, val));
                    // let ack = new_dicr.0 &  0x7f00_0000;
                    //
                    // new_dicr.0 &= !ack;
                    // system.dma.dicr.0 &= !ack;
                    //
                    // // new_dicr.set_irq_flags(system.dma.dicr.irq_flags() & !new_dicr.irq_flags()); // write 1 to clear
                    // new_dicr.set_master_irq(system.dma.dicr.master_irq()); // bit 31 is read-only
                    // system.dma.dicr = new_dicr;
                    // system.dma.dicr.update_master_irq();
                }
                _ => panic!("Unhandled DMA read at {:x} offset", offset),
            }
            // None
        }
        _ => panic!("Unhandled DMA read at {:x} offset", offset),
    };
    // if let Some(port) = active_port {
    //     self.do_dma(port, 64)
    // }
}

pub fn write_interrupt(system: &mut System, val: u32) {
    let prev_irq_pending = system.dma.interrupt.pending();

    system.dma.interrupt.write(val.as_u32());

    if !prev_irq_pending && system.dma.interrupt.pending() {
        system.irqctl.set_dma();
    }

    log::debug!(
        "DMA interrupt register write: {val:08X} {:X?}",
        system.dma.interrupt
    );
}
fn maybe_schedule_process_dma(system: &mut System) {
    if let Some((next_active_cycles, port)) = system
        .dma
        .channels
        .iter()
        .enumerate()
        .filter_map(|(i, chan)| {
            let port = Port::from_index(i as u8);
            (chan.transfer_active && system.dma.control.channel_enabled[port as usize])
                .then_some((chan.next_active_cycles, i))
        })
        .min_by_key(|x| x.0)
    {
        let cycles = //std::cmp::max(
            // system.scheduler.cycle+1,
            std::cmp::max(system.dma.global_next_active_cycles, next_active_cycles);
        // );
        // let cycles = schedule_cycles - system.scheduler.cycle;
        system.scheduler.min_or_push(Event::Dma, cycles);
    }
}

pub fn dma_event(system: &mut System, cycle: u64) {
    if cycle < system.dma.global_next_active_cycles {
        system
            .scheduler
            .update_or_push(Event::Dma, system.dma.global_next_active_cycles);
        return;
    }

    system.dma.cpu_wait_cycles = 0;

    for i in system.dma.control.channels_in_priority_order {
        let port = Port::from_index(i as u8);
        if !system.dma.control.channel_enabled[port as usize] {
            break;
        }

        let chan = &system.dma[port];
        if !chan.transfer_active || chan.next_active_cycles > cycle {
            continue;
        }
        match port {
            Port::MdecIn => {
                // if !system.mdec.data_in_request() {
                //     system.dma[port].next_active_cycles = system.scheduler.cycle + 16;
                //     continue;
                // }
                system.dma.cpu_wait_cycles = do_mdec_in(system, cycle);
                if !system.dma[port].transfer_active {
                    set_channel_irq(system, port, true);
                }
                break;
            }
            Port::MdecOut => {
                if !system.mdec.data_out_request() && system.dma[port].num_blocks != 0 {
                    system.dma[port].next_active_cycles = system.scheduler.cycle + 16;
                    println!("mdec out stall");
                    continue;
                }

                // if !system.mdec.dma_can_read() {
                //     continue;
                // }
                system.dma.cpu_wait_cycles = do_mdec_out(system, cycle);
                if !system.dma[port].transfer_active {
                    set_channel_irq(system, port, true);
                }
                break;
            }
            Port::Gpu => {
                // println!("dma gpu");
                system.dma.cpu_wait_cycles = do_gpu(system);
                if !system.dma[port].transfer_active {
                    set_channel_irq(system, port, true);
                }
                break;
            }
            Port::CdRom => {
                let cdrom = &system.dma[port];
                system.dma.cpu_wait_cycles = cdrom.block_size as u64 * 24;
                do_cdrom(system);
                system.dma[Port::CdRom].transfer_active = false;
                set_channel_irq(system, port, true);
                break;
            }
            Port::Spu => {
                system.dma.cpu_wait_cycles = do_spu(system);
                if !system.dma[port].transfer_active {
                    set_channel_irq(system, port, true);
                }
                break;
            }
            Port::Pio => todo!(),
            Port::Otc => {
                let otc = &system.dma[port];
                system.dma.cpu_wait_cycles = otc.block_size as u64 * 17 / 16;
                do_otc(system);
                break;
            }
        }
    }

    system.dma.global_next_active_cycles = cycle + system.dma.cpu_wait_cycles;

    maybe_schedule_process_dma(system);
}

fn set_channel_irq(system: &mut System, port: Port, is_full_transfer: bool) {
    // let chan_mask = 1_u8 << port as u8;
    // println!("before dma interrupt {}", port as u8);

    let channel = port as usize;
    if (system.dma.interrupt.channel_irq_enabled & (1 << channel)) == 0 {
        // DMA interrupt pending flags are only set if interrupts are enabled for that channel
        return;
    }
    log::debug!("Setting DMA interrupt flag for DMA{channel}");

    let prev_pending = system.dma.interrupt.pending();
    system.dma.interrupt.channel_irq_pending |= 1 << channel;

    // system.dma.interrupt.update_master_irq();
    if !prev_pending && system.dma.interrupt.pending() {
        // IRQ2 is set when DMA interrupt pending goes from 0 to 1
        system.irqctl.set_dma();
        // interrupt_registers.set_interrupt_flag(InterruptType::Dma);

        // log::debug!("Set IRQ2 bit in I_STAT");
    }

    // if system.dma.interrupt.irq_mask() & chan_mask == 0 {
    //     return;
    // }
    // let mode_bit = if is_full_transfer {
    //     true
    //     // system.dma.dicr.irq_mode() & chan_mask == 0
    // } else {
    //     system.dma.interrupt.irq_mode() & chan_mask != 0
    // };

    // if mode_bit {
    //     system
    //         .dma
    //         .interrupt
    //         .set_irq_flags(system.dma.interrupt.irq_flags() | chan_mask);
    //     let prev_pending = system.dma.interrupt.master_irq();
    //     system.dma.interrupt.update_master_irq();
    //
    //     if system.dma.interrupt.master_irq() & !prev_pending {
    //         println!("dma interrupt {}", port as u8);
    //         system.irqctl.set_dma();
    //     }
    // }
}

fn transfer_block_to_ram(
    system: &mut System,
    port: Port,
    mut read_fn: impl FnMut(&mut System) -> u32,
) {
    let channel = &system.dma[port];
    let mut address = channel.start_address & !3;
    let block_size = channel.block_size;
    let step = channel.step;
    for _ in 0..block_size {
        let word = read_fn(system);
        system.store(address, word);
        address = step.apply(address);
    }

    let channel = &mut system.dma[port];
    channel.start_address = address;
    channel.num_blocks -= 1;
}

fn transfer_block_from_ram(
    system: &mut System,
    port: Port,
    mut write_fn: impl FnMut(&mut System, u32),
) {
    let channel = &system.dma[port];
    let mut address = channel.start_address & !3;
    let block_size = channel.block_size;
    let step = channel.step;
    for _ in 0..block_size {
        let word = system.load(address);
        write_fn(system, word);

        address = step.apply(address);
    }

    let channel = &mut system.dma[port];
    channel.start_address = address;
    channel.num_blocks -= 1;
}

fn do_mdec_in(system: &mut System, event_cycle: u64) -> u64 {
    let chan = &system.dma[Port::MdecIn];
    let block_size = chan.block_size;
    // let step = chan.addr_step();

    // println!("mdec in, block size: {}", block_size);
    if system.dma[Port::MdecIn].num_blocks == 0 {
        system.dma[Port::MdecIn].transfer_active = false;
        // println!("mdec in finished, block size: {}", system.dma[Port::MdecIn].block.size);
        return 0;
    }

    // let mut boost = 2;
    // while system.dma[Port::MdecIn].block.count > 0 && boost > 0 {
    // while system.dma[Port::MdecIn].block.count > 0 {
    transfer_block_from_ram(system, Port::MdecIn, |system, w| {
        system.mdec.write_command(w)
    });
    // boost -= 1;
    // }

    // while system.dma[Port::MdecIn].block.count > 0 {
    // for _ in 0..block_size {
    //     let chan = &system.dma[Port::MdecIn];
    //     let v = system.load::<u32>(chan.maddr);
    //     let chan = &mut system.dma[Port::MdecIn];
    //     chan.maddr = chan.maddr.wrapping_add(step);
    //     system.mdec.store(0, v);
    // }
    // system.dma[Port::MdecIn].block.count -= 1;
    // }
    // if system.dma[Port::MdecIn].block.count == 0 {
    //     system.dma[Port::MdecIn].ctrl.reset_active();
    // }

    let cpu_wait_cycles = block_size as u64 * 17 / 16;

    let chan = &mut system.dma[Port::MdecIn];
    chan.next_active_cycles = event_cycle + cpu_wait_cycles;
    // system.scheduler.schedule(Event::Dma(0), cpu_wait_cycles, None);
    // set_channel_irq(system, Port::MdecIn, false);

    cpu_wait_cycles
}

fn do_mdec_out(system: &mut System, event_cycle: u64) -> u64 {
    let chan = &system.dma[Port::MdecOut];
    // if !chan.ctrl.start() {
    //     return;
    // }
    // if !system.mdec.dma_can_read() {
    //     return;
    // }
    // if !system.dma.dpcr.mdecout_enabled() {
    //     return;
    // }
    let block_size = chan.block_size;
    // let block_count = system.dma[Port::MdecOut].num_blocks as u64;
    // println!("do mdec out, bc: {}", block_count);
    // let step = chan.addr_step();
    if system.dma[Port::MdecOut].num_blocks == 0 {
        // system.dma[Port::MdecOut].ctrl.set_start(false);
        system.dma[Port::MdecOut].transfer_active = false;
        // println!("mdec out finished, block size: {}", block_size);
        return 0;
    }
    // let mut boost = 4;
    // while system.dma[Port::MdecOut].block.count > 0 && boost > 0{
    // while system.dma[Port::MdecOut].block.count > 0 {
    transfer_block_to_ram(system, Port::MdecOut, |s| s.mdec.read_data());
    // boost -= 1;
    // }

    // while system.dma[Port::MdecOut].block.count > 0 {
    // for _ in 0..block_size {
    //     let chan = &system.dma[Port::MdecOut];
    //     let v = system.mdec.load::<u32>(0);
    //     system.store::<u32>(chan.maddr, v);
    //     let chan = &mut system.dma[Port::MdecOut];
    //     chan.maddr = chan.maddr.wrapping_add(step);
    // }
    // system.dma[Port::MdecOut].block.count -= 1;
    // }
    // if system.dma[Port::MdecOut].block.count == 0 {
    //     system.dma[Port::MdecOut].ctrl.set_start(false);
    //     // system.dma[Port::MdecOut].ctrl.reset_active();
    // }
    let cpu_wait_cycles = 1 * block_size as u64 * 17 / 16;
    let chan = &mut system.dma[Port::MdecOut];
    chan.next_active_cycles = event_cycle + cpu_wait_cycles + 256;
    // chan.next_active_cycles = system.scheduler.cycle + cpu_wait_cycles;

    // set_channel_irq(system, Port::MdecOut, false);
    // system.scheduler.schedule(Event::Dma(1), cpu_wait_cycles + 256, None);
    cpu_wait_cycles

    // set_channel_irq(system, Port::MdecOut, true);
}

fn do_gpu(system: &mut System) -> u64 {
    let chan = &system.dma[Port::Gpu];
    // if !chan.ctrl.is_active() {
    //     return;
    // }
    match chan.transfer_mode {
        TransferMode::Burst => {
            panic!("burst for gpu is not supported");
        }
        TransferMode::Block => do_gpu_sync_mode_slice(system),
        TransferMode::LinkedList => do_gpu_sync_mode_linked_list(system),
    }
}

pub fn do_gpu_sync_mode_slice(system: &mut System) -> u64 {
    let chan = &system.dma[Port::Gpu];

    let step = chan.step;
    let block_size = chan.block_size;
    let block_count = chan.num_blocks;

    if block_count == 0 {
        system.dma[Port::Gpu].transfer_active = false;
        return 0;
    }

    match chan.direction {
        DmaDirection::ToRam => {
            // for _ in 0..block_count {
            for _ in 0..block_size {
                let v = system.gpu.read();
                let chan = &system.dma[Port::Gpu];
                system.store(chan.start_address, v);
                let chan = &mut system.dma[Port::Gpu];
                chan.start_address = step.apply(chan.start_address);
            }

            system.dma[Port::Gpu].num_blocks -= 1;

            // set_channel_irq(system, Port::Gpu, false);
            // }
        }
        DmaDirection::FromRam => {
            // for _ in 0..block_count {
            for _ in 0..block_size {
                let chan = &system.dma[Port::Gpu];
                let v = system.load::<u32>(chan.start_address);
                system.gpu.gp0(v);
                let chan = &mut system.dma[Port::Gpu];
                chan.start_address = step.apply(chan.start_address);
            }
            system.dma[Port::Gpu].num_blocks -= 1;
            // set_channel_irq(system, Port::Gpu, false);
            // }
        }
    };

    // if system.dma[Port::Gpu].block_count() == 0 {
    //     system.dma[Port::Gpu].ctrl.reset_active();
    // }
    let cpu_wait_cycles = block_size as u64 * 17 / 16;
    let chan = &mut system.dma[Port::Gpu];
    chan.next_active_cycles = system.scheduler.cycle + cpu_wait_cycles;

    cpu_wait_cycles
    // set_channel_irq(system, Port::Gpu, true);
}

pub fn do_gpu_sync_mode_linked_list(system: &mut System) -> u64 {
    let chan = &system.dma[Port::Gpu];

    let mut addr = chan.start_address & !3; //0x1ffffc;
    if addr & (1 << 23) != 0 {
        system.dma[Port::Gpu].transfer_active = false;
        return 0;
    }
    // while addr != 0xffffff {
    let hdr = system.load::<u32>(addr);
    let word_count = hdr >> 24;

    for i in 0..word_count {
        let data_addr = addr + 4 * (i + 1);
        let v = system.load::<u32>(data_addr);
        system.gpu.gp0(v);
    }

    // set_channel_irq(system, Port::Gpu, false);
    addr = hdr & 0xffffff;
    // }
    system.dma[Port::Gpu].start_address = addr;
    if addr & (1 << 23) != 0 {
        system.dma[Port::Gpu].transfer_active = false;
    }
    let (cpu_wait_cycles, next_active_cycles) = if word_count == 0 {
        (0, system.scheduler.cycle + 16)
    } else {
        let cpu_wait_cycles = word_count as u64 * 17 / 16;
        let next_active_cycles = system.scheduler.cycle + u64::from(cpu_wait_cycles) + 128;
        (cpu_wait_cycles, next_active_cycles)
    };
    let chan = &mut system.dma[Port::Gpu];
    chan.next_active_cycles = next_active_cycles;

    cpu_wait_cycles
}

fn do_cdrom(system: &mut System) {
    let chan = &system.dma[Port::CdRom];
    let block_size = chan.block_size;

    let mut addr = chan.start_address & !3;

    let mut bytes = [0; 4];
    match chan.direction {
        DmaDirection::ToRam => {
            // for _ in 0..block_count {
            for _ in 0..block_size {
                for byte in &mut bytes {
                    *byte = system.cdrom.read_data_fifo();
                }
                system.store(addr, u32::from_le_bytes(bytes));
                addr = addr.wrapping_add(4);
            }
        }
        DmaDirection::FromRam => {
            unreachable!("not possible")
        }
    };


    // system.dma[Port::CdRom].transfer_active = false;
    // set_channel_irq(system, Port::CdRom, true);
}
fn do_spu(system: &mut System) -> u64 {
    let chan = &system.dma[Port::Spu];
    if system.dma[Port::Spu].num_blocks == 0 {
        system.dma[Port::Spu].transfer_active = false;
        return 0;
    }
    // if !chan.ctrl.is_active() {
    //     return;
    // }
    let step = chan.step;
    let block_size = chan.block_size;
    let block_count = chan.num_blocks;

    match chan.direction {
        DmaDirection::ToRam => {
            // for _ in 0..block_count {
            for _ in 0..block_size {
                let v = system.spu.ram_read::<4>();
                let chan = &system.dma[Port::Spu];
                system.store(chan.start_address, v);
                let chan = &mut system.dma[Port::Spu];
                chan.start_address = step.apply(chan.start_address);//chan.maddr.wrapping_add(addr_inc);
            }
            // set_channel_irq(system, Port::Spu, false);
            // }
            system.dma[Port::Spu].num_blocks -= 1;
        }
        DmaDirection::FromRam => {
            // for _ in 0..block_count {
            for _ in 0..block_size {
                let chan = &system.dma[Port::Spu];
                let v = system.load::<u32>(chan.start_address);
                system.spu.ram_write::<4>(v);
                let chan = &mut system.dma[Port::Spu];
                chan.start_address = step.apply(chan.start_address);//chan.maddr.wrapping_add(addr_inc);
            }
            // set_channel_irq(system, Port::Spu, false);
            // }
            system.dma[Port::Spu].num_blocks -= 1;
        }
    };

    // if system.dma[Port::Spu].block_count() == 0 {
    //     system.dma[Port::Spu].ctrl.reset_active();
    // }
    let cpu_wait_cycles = 4 * block_size as u64;
    system.dma[Port::Spu].next_active_cycles = system.scheduler.cycle + cpu_wait_cycles + 64;
    cpu_wait_cycles

    // set_channel_irq(system, Port::Spu, true);
}
fn do_otc(system: &mut System) {
    let chan = &system.dma[Port::Otc];
    // if !chan.ctrl.is_active() {
    //     return;
    // }
    // if !system.dma.dpcr.otc_enabled() {
    //     return;
    // }
    // let transfer_len = chan.block_size * chan.num_blocks;
    let block_size = chan.block_size;

    let mut addr = chan.start_address & !3;

    for i in 0..chan.block_size {
        let next_addr = addr.wrapping_sub(4) & 0xffffff;
        let hdr = if i == block_size - 1 {
            0xffffff
        } else {
            next_addr
        };
        system.store::<u32>(addr, hdr);
        addr = next_addr;
    }
    system.dma[Port::Otc].transfer_active = false;
    set_channel_irq(system, Port::Otc, true);
}

impl Dma {
    pub fn new() -> Dma {
        let mut channels = array::from_fn(|_| Channel::default());
        channels[Port::Otc as usize] = Channel::otc();
        Dma {
            control: DmaControlRegister::new(),
            interrupt: DmaInterruptRegister::default(),
            channels,
            // channels_in_priority_order: array::from_fn(|i| i),
            cpu_wait_cycles: 0,
            global_next_active_cycles: 0,
        }
    }

    // $1F801080 + N*$10: Dn_MADR (DMA base address)
    pub fn read_channel_address(&self, address: u32) -> u32 {
        let channel = (address >> 4) & 7;
        assert!(channel < 7, "DMA channel should always be 0-6");

        self.channels[channel as usize].start_address
    }

    // $1F801080 + N*$10: Dn_MADR (DMA base address)
    pub fn write_channel_address(&mut self, address: u32, value: u32) {
        let channel = (address >> 4) & 7;
        assert!(channel < 7, "DMA channel should always be 0-6");

        self.channels[channel as usize].start_address = value & 0x1FFFFF;

        log::trace!(
            "DMA{channel} address: {:06X}",
            self.channels[channel as usize].start_address
        );
    }

    // $1F801084 + N*$10: Dn_BCR (DMA block control)
    pub fn read_channel_length(&self, address: u32) -> u32 {
        let channel = (address >> 4) & 7;
        assert!(channel < 7, "DMA channel should always be 0-6");

        let channel_config = &self.channels[channel as usize];
        (channel_config.block_size & 0xFFFF) | (channel_config.num_blocks << 16)
    }

    // $1F801084 + N*$10: Dn_BCR (DMA block control)
    pub fn write_channel_length(&mut self, address: u32, value: u32) {
        let channel = (address >> 4) & 7;
        assert!(channel < 7, "DMA channel should always be 0-6");

        let channel_config = &mut self.channels[channel as usize];
        channel_config.block_size = value & 0xFFFF;
        channel_config.num_blocks = value >> 16;

        if channel_config.block_size == 0 {
            channel_config.block_size = 0x10000;
        }

        if channel_config.num_blocks == 0 {
            channel_config.num_blocks = 0x10000;
        }

        log::trace!(
            "DMA{channel} length: block_size={:04X}, block_amount={:04X}",
            channel_config.block_size,
            channel_config.num_blocks
        );
    }

    // $1F801088 + N*$10: Dn_CHCR (DMA channel control)
    pub fn read_channel_control(&self, address: u32) -> u32 {
        let channel = (address >> 4) & 7;
        assert!(channel < 7, "DMA channel should always be 0-6");

        let channel_config = &self.channels[channel as usize];

        (channel_config.direction as u32)
            | ((channel_config.step as u32) << 1)
            | (u32::from(channel_config.chopping_enabled) << 8)
            | ((channel_config.transfer_mode as u32) << 9)
            | (channel_config.chopping_dma_window_size << 16)
            | (channel_config.chopping_cpu_window_size << 20)
            | (u32::from(channel_config.transfer_active) << 24)
    }
    // $1F801088 + N*$10: Dn_CHCR (DMA channel control)
    pub fn write_channel_control(&mut self, address: u32, value: u32, scheduler: &mut Scheduler) {
        let channel = ((address >> 4) & 7) as usize;
        assert!(channel < 7, "DMA channel should always be 0-6");

        let channel_config = &mut self.channels[channel];
        const OTC: usize = 6;

        if channel != OTC {
            // Only channels 0-5 are allowed to change most channel settings
            // Channel 6 (OTC) can only start DMA through the control register, nothing else

            channel_config.direction = DmaDirection::from_bit(bits!(value, 0));
            channel_config.step = Step::from_bit(bits!(value, 1));
            channel_config.chopping_enabled = bits!(value, 8);
            channel_config.transfer_mode = TransferMode::from_bits(value >> 9);
            channel_config.chopping_dma_window_size = (value >> 16) & 7;
            channel_config.chopping_cpu_window_size = (value >> 20) & 7;

            log::debug!("DMA{channel} channel control write: {value:08X}");
            log::debug!("  Direction: {:?}", channel_config.direction);
            log::debug!("  Step: {:?}", channel_config.step);
            log::debug!("  Sync mode: {:?}", channel_config.transfer_mode);
            log::debug!("  Chopping enabled: {}", channel_config.chopping_enabled);
            log::debug!(
                "  Chopping DMA window size: {}",
                1 << channel_config.chopping_dma_window_size
            );
            log::debug!(
                "  Chopping CPU window size: {}",
                1 << channel_config.chopping_cpu_window_size
            );
            log::debug!("  Transfer active: {}", bits!(value, 24));
        }

        let start_transfer = bits!(value, 24);
        channel_config.transfer_active = start_transfer;

        if start_transfer {
            scheduler.min_or_push(Event::Dma,scheduler.cycle);
        }
    }


    // pub fn master_enabled(&self, port: Port) -> bool {
    //     let dpcr = Control(self.control);
    //     match port {
    //         Port::MdecIn => dpcr.mdecin_enabled(),
    //         Port::MdecOut => dpcr.mdecout_enabled(),
    //         Port::Gpu => dpcr.gpu_enabled(),
    //         Port::CdRom => dpcr.cdrom_enabled(),
    //         Port::Spu => dpcr.spu_enabled(),
    //         Port::Pio => dpcr.pio_enabled(),
    //         Port::Otc => dpcr.otc_enabled(),
    //     }
    // }

    // pub fn irq(&self) -> bool {
    //     let channel_irq = self.channel_irq_flags & self.channel_irq_enable;
    //     self.force_irq || (self.irq_enable && channel_irq != 0)
    // }

    // pub fn interrupt(&self) -> u32 {
    //     let mut r = 0;
    //
    //     r |= self.irq_dummy as u32;
    //     r |= (self.force_irq as u32) << 15;
    //     r |= (self.channel_irq_enable as u32) << 16;
    //     r |= (self.irq_enable as u32) << 23;
    //     r |= (self.channel_irq_flags as u32) << 24;
    //     r |= (self.irq() as u32) << 31;
    //
    //     r
    // }

    // pub fn set_interrupt(system: &mut System, val: u32) {
    //     let prev_irq = system.dma.irq();
    //     system.dma.irq_dummy = (val & 0x3f) as u8;
    //
    //     system.dma.force_irq = (val >> 15) & 1 != 0;
    //     system.dma.channel_irq_enable = ((val >> 16) & 0x7f) as u8;
    //     system.dma.irq_enable = (val >> 23) & 1 != 0;
    //
    //     // writing 1 to a flag resets it
    //     let ack = ((val >> 24) & 0x3f) as u8;
    //     system.dma.channel_irq_flags &= !ack; // TODO: (and, additionally, IRQ3 (DMA) must be acknowledged via Port 1F801070h).
    //
    //     if !prev_irq && system.dma.irq() {
    //         system.irqctl.status.set_dma(true);
    //     }
    // }

    // pub fn done(system: &mut System, port: Port) {
    //     system.dma.channel_mut(port).done();
    //
    //     let prev_irq = system.dma.irq();
    //
    //     let it_en = system.dma.channel_irq_enable & (1 << (port as usize));
    //
    //     system.dma.channel_irq_flags |= it_en;
    //
    //     if !prev_irq && system.dma.irq() {
    //         system.irqctl.status.set_dma(true);
    //     }
    //
    // }

    // pub fn channel(&self, port: Port) -> Channel {
    //     self.channels[port as usize]
    // }
    // pub fn channel_mut(&mut self, port: Port) -> &mut Channel {
    //     &mut self.channels[port as usize]
    // }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
enum DmaDirection {
    #[default]
    ToRam = 0,
    FromRam = 1,
}

impl DmaDirection {
    fn from_bit(bit: bool) -> Self {
        if bit { Self::FromRam } else { Self::ToRam }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
enum Step {
    #[default]
    Forwards = 0,
    Backwards = 1,
}

pub const MAIN_RAM_LEN: usize = 2 * 1024 * 1024;
pub const MAIN_RAM_MASK: u32 = (MAIN_RAM_LEN - 1) as u32;

impl Step {
    fn from_bit(bit: bool) -> Self {
        if bit { Self::Backwards } else { Self::Forwards }
    }

    fn apply(self, address: u32) -> u32 {
        match self {
            Self::Forwards => address.wrapping_add(4) & MAIN_RAM_MASK,
            Self::Backwards => address.wrapping_sub(4) & MAIN_RAM_MASK,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
enum TransferMode {
    // Transfer all at once; used for CD-ROM and OTC
    #[default]
    Burst = 0,
    // Transfer in blocks according to DMA request signal; used for GPU (data), SPU, and MDEC
    Block = 1,
    // Linked list mode; used for GPU (command lists)
    LinkedList = 2,
}

impl TransferMode {
    fn from_bits(bits: u32) -> Self {
        match bits & 3 {
            0 => Self::Burst,
            1 => Self::Block,
            2 => Self::LinkedList,
            3 => {
                log::error!("Unexpected DMA sync mode of 3");
                Self::Burst
            }
            _ => unreachable!("value & 3 is always <= 3"),
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Channel {
    start_address: u32,
    // total length for SyncMode=0, block size for SyncMode=1
    block_size: u32,
    // only applicable for SyncMode=1
    num_blocks: u32,
    direction: DmaDirection,
    step: Step,
    transfer_mode: TransferMode,
    chopping_enabled: bool,
    // Both chopping sizes are in 2^N units, e.g. N=3 -> 8
    chopping_dma_window_size: u32,
    chopping_cpu_window_size: u32,
    transfer_active: bool,
    next_active_cycles: u64,
}
impl Channel {
    fn otc() -> Self {
        Self {
            step: Step::Backwards,
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Port {
    MdecIn = 0,
    MdecOut = 1,
    Gpu = 2,
    CdRom = 3,
    Spu = 4,
    Pio = 5,
    Otc = 6,
}

impl Port {
    pub fn from_index(index: u8) -> Port {
        match index {
            0 => Port::MdecIn,
            1 => Port::MdecOut,
            2 => Port::Gpu,
            3 => Port::CdRom,
            4 => Port::Spu,
            5 => Port::Pio,
            6 => Port::Otc,
            n => panic!("Unknown dma port {n}"),
        }
    }
}
/*
  0-2   DMA0, MDECin  Priority      (0..7; 0=Highest, 7=Lowest)
  3     DMA0, MDECin  Master Enable (0=Disable, 1=Enable)
  4-6   DMA1, MDECout Priority      (0..7; 0=Highest, 7=Lowest)
  7     DMA1, MDECout Master Enable (0=Disable, 1=Enable)
  8-10  DMA2, GPU     Priority      (0..7; 0=Highest, 7=Lowest)
  11    DMA2, GPU     Master Enable (0=Disable, 1=Enable)
  12-14 DMA3, CDROM   Priority      (0..7; 0=Highest, 7=Lowest)
  15    DMA3, CDROM   Master Enable (0=Disable, 1=Enable)
  16-18 DMA4, SPU     Priority      (0..7; 0=Highest, 7=Lowest)
  19    DMA4, SPU     Master Enable (0=Disable, 1=Enable)
  20-22 DMA5, PIO     Priority      (0..7; 0=Highest, 7=Lowest)
  23    DMA5, PIO     Master Enable (0=Disable, 1=Enable)
  24-26 DMA6, OTC     Priority      (0..7; 0=Highest, 7=Lowest)
  27    DMA6, OTC     Master Enable (0=Disable, 1=Enable)
  28-30 CPU memory access priority  (0..7; 0=Highest, 7=Lowest)
  31    No effect, should be CPU memory access enable (R/W)
*/
bitfield::bitfield! {
    #[derive(Default, Serialize, Deserialize)]
    struct Control(u32);
    mdecin_prio,    _ : 0,2;
    mdecin_enabled, _: 3;
    mdecout_prio, _:4,6;
    mdecout_enabled, _: 7;
    gpu_prio, _: 8,10;
    gpu_enabled, _: 11;
    cdrom_prio, _: 12,14;
    cdrom_enabled, _: 15;
    spu_prio, _: 16,18;
    spu_enabled, _: 19;
    pio_prio, _: 20,22;
    pio_enabled, _: 23;
    otc_prio, _: 24,26;
    otc_enabled, _: 27;
    mem_access_prio, _: 28,30;
}

impl Control {
    pub fn channel_enabled(&self, p: Port) -> bool {
        match p {
            Port::MdecIn => self.mdecin_enabled(),
            Port::MdecOut => self.mdecout_enabled(),
            Port::Gpu => self.gpu_enabled(),
            Port::CdRom => self.cdrom_enabled(),
            Port::Spu => self.spu_enabled(),
            Port::Pio => self.pio_enabled(),
            Port::Otc => self.otc_enabled(),
        }
    }

    // pub fn channels_in_priority_order(&self) -> [u8; 7] {
    //     let mut priorities = [
    //         (6, self.otc_prio()),
    //         (5, self.pio_prio()),
    //         (4, self.spu_prio()),
    //         (3, self.cdrom_prio()),
    //         (2, self.gpu_prio()),
    //         (1, self.mdecout_prio()),
    //         (0, self.mdecin_prio()),
    //     ];
    //     priorities.sort_by(|a, b| {
    //         self.channel_enabled(Port::from_index(a.0))
    //             .cmp(&self.channel_enabled(Port::from_index(b.0)))
    //             .reverse()
    //             .then(a.1.cmp(&b.1))
    //             .then(a.0.cmp(&b.0))
    //     });
    //     let priorities = priorities.map(|x| x.0);
    //     priorities
    // }
}

bitfield::bitfield! {
    #[derive(Default, Serialize, Deserialize, Clone, Copy)]
    struct ChanControl(u32);
    impl Debug;
    direction, set_direction: 0;
    addr_inc, set_addr_incr: 1;
    // u8, from into Direction, direction, set_direction: 0;
    // u8, from into Step, addr_inc, set_addr_incr: 1;
    // u8, into Sync, sync_mode, _: 9,10;
    chopping_dma, _: 16,18;
    chopping_cpu, _: 20,22;
    start, set_start: 24;
    force_start, set_force_start: 28;
    pause, set_pause: 29;
    snooping, _: 30;
}

impl ChanControl {
    fn get_direction(self) -> Direction {
        if self.direction() {
            Direction::FromRam
        } else {
            Direction::ToRam
        }
    }
    fn sync_mode(self) -> Sync {
        match (self.0 >> 9) & 3 {
            0 => Sync::Burst,
            1 => Sync::Slice,
            2 => Sync::LinkedList,
            _ => unimplemented!("Unknown DMA sync mode"),
        }
    }
    pub fn is_active(&self) -> bool {
        (self.start() || self.force_start()) && !self.pause()
    }
    pub fn reset_active(&mut self) {
        self.set_start(false);
        self.set_force_start(false);
    }
}

#[derive(Default, Serialize, Deserialize, Clone, Copy)]
struct BlockCtrl {
    size: u16,
    count: u16,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Debug)]
pub enum Direction {
    ToRam = 0,
    FromRam = 1,
}

impl From<u8> for Direction {
    fn from(value: u8) -> Self {
        match value {
            0 => Self::ToRam,
            1 => Self::FromRam,
            _ => unreachable!(),
        }
    }
}

impl From<Direction> for u8 {
    fn from(value: Direction) -> Self {
        match value {
            Direction::ToRam => 0,
            Direction::FromRam => 1,
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, Debug)]
pub enum Sync {
    Burst = 0, // burst
    Slice = 1, // slice
    LinkedList = 2,
}

impl From<u8> for Sync {
    fn from(value: u8) -> Self {
        match value {
            0 => Self::Burst,
            1 => Self::Slice,
            2 => Self::LinkedList,
            _ => unreachable!("got unreachable value: 0x{:x}", value),
        }
    }
}

impl From<Sync> for u8 {
    fn from(value: Sync) -> Self {
        match value {
            Sync::Burst => 0,
            Sync::Slice => 1,
            Sync::LinkedList => 2,
        }
    }
}

bitfield::bitfield! {
    #[derive(Default, Serialize, Deserialize, Clone)]
    struct InterruptReg(u32);
    impl Debug;
    u8, irq_mode, _: 6,0;
    bus_error, _: 15;
    u8, irq_mask, _: 22,16;
    master_enable, _: 23;
    u8, irq_flags, set_irq_flags: 30,24;
    master_irq, set_master_irq: 31;
}

impl InterruptReg {
    fn update_master_irq(&mut self) {
        let irq_pending = self.irq_flags() & self.irq_mask() != 0;
        self.set_master_irq(self.bus_error() || (self.master_enable() && irq_pending));
    }
    // pub fn irq_mask(&self) -> u8 {
    //     ((self.0 >> 16) & 0x3F) as u8
    // }

    // pub fn irq_mode(&self) -> u8 {
    //     (self.0 & 0x3F) as u8
    // }
    // pub fn irq_flags(&self) -> u8 {
    //     ((self.0 >> 24) & 0x3F) as u8
    // }

    // pub fn set_irq_flags(&mut self, flags: u8) {
    //     let mask = 0x3F << 24;
    //     self.0 = (self.0 & !mask) | (((flags & 0x3f) as u32) << 24);
    // }
}
