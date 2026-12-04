use std::{
    array,
    ops::{Index, IndexMut},
};

use crate::{
    scheduler::Event,
    system::{AccessWidth, Addressable, System},
};
use serde::{Deserialize, Serialize};
#[derive(Serialize, Deserialize)]
pub struct Dma {
    dpcr: Control,
    dicr: InterruptReg,
    channels: [Channel; 7],
    pub cpu_wait_cycles: u64,
    global_next_active_cycles: u64,
    channels_in_priority_order: [usize; 7],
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
                0 => channel.maddr,
                4 => channel.block_control(),
                8 => channel.ctrl.0,
                _ => panic!("Unhandled DMA read at {:x} offset {major}.{minor}", offset),
            }
        }
        7 => match minor {
            0 => system.dma.dpcr.0,
            4 => system.dma.dicr.0,
            _ => panic!("Unhandled DMA read at {:x} offset {major}.{minor}", offset),
        },
        _ => panic!("Unhandled DMA read at {:x} offset", offset),
    };
    T::from_u32(r >> (align * 8))
}

pub fn store<T: Addressable>(system: &mut System, offset: u32, val: T) {
    // if T::width() != AccessWidth::Word {
    //     panic!("Unhandled {:?} DMA store", T::width())
    // }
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
                0 => channel.maddr = partial_write(channel.maddr, offset, val),
                4 => {
                    let block = channel.block_control();
                    channel.set_block_control(partial_write(block, offset, val))
                }
                8 => {
                    // let was_active = channel.ctrl.start();
                    // println!("0b{:b}", val.as_u32());
                    let started = channel.ctrl.start();
                    channel.ctrl.0 = partial_write(channel.ctrl.0, offset, val);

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

                    if port == Port::MdecIn {
                        if channel.ctrl.start() {
                            println!("request mdecin");
                        } else {
                            println!("stop mdecin");
                        }
                    }

                    if port == Port::MdecOut {
                        if channel.ctrl.start() {
                            println!("request mdecout");
                        } else {
                            println!("stop mdecout");
                        }
                    }

                    if channel.ctrl.start() {
                        system
                            .scheduler
                            .min_or_push(Event::Dma, system.scheduler.cycle);
                    }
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
                    system.dma.dpcr.0 = partial_write(system.dma.dpcr.0, offset, val);
                    maybe_schedule_process_dma(system);
                }
                4 => {
                    let mut new_dicr = InterruptReg(partial_write(system.dma.dicr.0, offset, val));
                    new_dicr.set_irq_flags(system.dma.dicr.irq_flags() & !new_dicr.irq_flags()); // write 1 to clear
                    new_dicr.set_master_irq(system.dma.dicr.master_irq()); // bit 31 is read-only
                    system.dma.dicr = new_dicr;
                    system.dma.dicr.update_master_irq();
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
pub fn partial_write<T: Addressable>(base: u32, addr: u32, value: T) -> u32 {
    match T::width() {
        AccessWidth::Byte => {
            let align = addr & 3;
            let shift = align * 8;
            let mask = 0xff_u32 << shift;
            (base & !mask) | (value.as_u32() << shift)
        }
        AccessWidth::Halfword => {
            let align = addr & 2;
            let shift = align * 8;
            let mask = 0xffff_u32 << shift;
            (base & !mask) | (value.as_u32() << shift)
        }
        AccessWidth::Word => value.as_u32(),
    }
}
fn maybe_schedule_process_dma(system: &mut System) {
    if let Some((next_active_cycles, port)) = system
        .dma
        .channels
        .iter()
        .enumerate()
        .filter_map(|(i, chan)| {
            let port = Port::from_index(i as u8);
            (chan.ctrl.start() && system.dma.dpcr.channel_enabled(port))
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

    for i in system.dma.channels_in_priority_order {
        let port = Port::from_index(i as u8);
        if !system.dma.dpcr.channel_enabled(port) {
            continue;
        }

        let chan = &system.dma[port];
        if !chan.ctrl.start() || chan.next_active_cycles > system.scheduler.cycle {
            continue;
        }
        match port {
            Port::MdecIn => {
                // if !system.mdec.data_in_request() {
                //     system.dma[port].next_active_cycles = system.scheduler.cycle + 16;
                //     continue;
                // }
                system.dma.cpu_wait_cycles = do_mdec_in(system, cycle);
                if !system.dma[port].ctrl.is_active() {
                    set_channel_irq(system, port, true);
                }
                break;
            }
            Port::MdecOut => {
                if !system.mdec.data_out_request() && system.dma[port].block.count != 0 {
                    system.dma[port].next_active_cycles = system.scheduler.cycle + 16;
                    println!("mdec out stall");
                    continue;
                }

                // if !system.mdec.dma_can_read() {
                //     continue;
                // }
                system.dma.cpu_wait_cycles = do_mdec_out(system, cycle);
                if !system.dma[port].ctrl.is_active() {
                    set_channel_irq(system, port, true);
                }
                break;
            }
            Port::Gpu => {
                // println!("dma gpu");
                system.dma.cpu_wait_cycles = do_gpu(system);
                if !system.dma[port].ctrl.is_active() {
                    set_channel_irq(system, port, true);
                }
                break;
            }
            Port::CdRom => {
                let cdrom = &system.dma[port];
                system.dma.cpu_wait_cycles = cdrom.block_size() as u64 * 24;
                do_cdrom(system);
                set_channel_irq(system, port, true);
                break;
            }
            Port::Spu => {
                system.dma.cpu_wait_cycles = do_spu(system);
                if !system.dma[port].ctrl.is_active() {
                    set_channel_irq(system, port, true);
                }
                break;
            }
            Port::Pio => todo!(),
            Port::Otc => {
                let otc = &system.dma[port];
                system.dma.cpu_wait_cycles = otc.block_size() as u64 * 17 / 16;
                do_otc(system);
                break;
            }
        }
    }

    system.dma.global_next_active_cycles = cycle + system.dma.cpu_wait_cycles;

    maybe_schedule_process_dma(system);
}

fn set_channel_irq(system: &mut System, port: Port, is_full_transfer: bool) {
    let chan_mask = 1_u8 << port as u8;
    // println!("before dma interrupt {}", port as u8);

    if system.dma.dicr.irq_mask() & chan_mask == 0 {
        return;
    }
    let mode_bit = if is_full_transfer {
        true
        // system.dma.dicr.irq_mode() & chan_mask == 0
    } else {
        system.dma.dicr.irq_mode() & chan_mask != 0
    };

    if mode_bit {
        system
            .dma
            .dicr
            .set_irq_flags(system.dma.dicr.irq_flags() | chan_mask);
        let prev_pending = system.dma.dicr.master_irq();
        system.dma.dicr.update_master_irq();

        if system.dma.dicr.master_irq() & !prev_pending {
            println!("dma interrupt {}", port as u8);
            system.irqctl.set_dma();
        }
    }
}

fn transfer_block_to_ram(
    system: &mut System,
    port: Port,
    mut read_fn: impl FnMut(&mut System) -> u32,
) {
    let channel = &system.dma[port];
    let mut address = channel.maddr & !3;
    let block_size = channel.block_size();
    let addr_step = channel.addr_step();
    for _ in 0..block_size {
        let word = read_fn(system);
        system.store(address, word);
        address = address + addr_step;
    }

    let channel = &mut system.dma[port];
    channel.maddr = address;
    channel.block.count -= 1;
}

fn transfer_block_from_ram(
    system: &mut System,
    port: Port,
    mut write_fn: impl FnMut(&mut System, u32),
) {
    let channel = &system.dma[port];
    let mut address = channel.maddr & !3;
    let block_size = channel.block_size();
    let addr_step = channel.addr_step();
    for _ in 0..block_size {
        let word = system.load(address);
        write_fn(system, word);

        address = address.wrapping_add(addr_step);
    }

    let channel = &mut system.dma[port];
    channel.maddr = address;
    channel.block.count -= 1;
}

fn do_mdec_in(system: &mut System, event_cycle: u64) -> u64 {
    let chan = &system.dma[Port::MdecIn];
    let block_size = chan.block_size();
    // let step = chan.addr_step();

    // println!("mdec in, block size: {}", block_size);
    if system.dma[Port::MdecIn].block.count == 0 {
        system.dma[Port::MdecIn].ctrl.reset_active();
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
    let block_size = chan.block_size();
    let block_count = system.dma[Port::MdecOut].block.count as u64;
    // println!("do mdec out, bc: {}", block_count);
    // let step = chan.addr_step();
    if system.dma[Port::MdecOut].block.count == 0 {
        // system.dma[Port::MdecOut].ctrl.set_start(false);
        system.dma[Port::MdecOut].ctrl.reset_active();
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
    match chan.ctrl.sync_mode() {
        Sync::Burst => {
            panic!("burst for gpu is not supported");
        }
        Sync::Slice => do_gpu_sync_mode_slice(system),
        Sync::LinkedList => do_gpu_sync_mode_linked_list(system),
    }
}

pub fn do_gpu_sync_mode_slice(system: &mut System) -> u64 {
    let chan = &system.dma[Port::Gpu];

    let addr_inc = chan.addr_step();
    let block_size = chan.block_size();
    let block_count = chan.block_count();

    if block_count == 0 {
        system.dma[Port::Gpu].ctrl.reset_active();
        return 0;
    }

    match chan.ctrl.get_direction() {
        Direction::ToRam => {
            // for _ in 0..block_count {
            for _ in 0..block_size {
                let v = system.gpu.read();
                let chan = &system.dma[Port::Gpu];
                system.store(chan.maddr, v);
                let chan = &mut system.dma[Port::Gpu];
                chan.maddr = chan.maddr.wrapping_add(addr_inc);
            }

            system.dma[Port::Gpu].dec_block_count();

            set_channel_irq(system, Port::Gpu, false);
            // }
        }
        Direction::FromRam => {
            // for _ in 0..block_count {
            for _ in 0..block_size {
                let chan = &system.dma[Port::Gpu];
                let v = system.load::<u32>(chan.maddr);
                system.gpu.gp0(v);
                let chan = &mut system.dma[Port::Gpu];
                chan.maddr = chan.maddr.wrapping_add(addr_inc);
            }
            system.dma[Port::Gpu].dec_block_count();
            set_channel_irq(system, Port::Gpu, false);
            // }
        }
    };

    if system.dma[Port::Gpu].block_count() == 0 {
        system.dma[Port::Gpu].ctrl.reset_active();
    }
    let cpu_wait_cycles = block_size as u64 * 17 / 16;
    let chan = &mut system.dma[Port::Gpu];
    chan.next_active_cycles = system.scheduler.cycle + cpu_wait_cycles;

    cpu_wait_cycles
    // set_channel_irq(system, Port::Gpu, true);
}

pub fn do_gpu_sync_mode_linked_list(system: &mut System) -> u64 {
    let chan = &system.dma[Port::Gpu];

    let mut addr = chan.maddr & !3; //0x1ffffc;
    if addr & (1 << 23) != 0 {
        system.dma[Port::Gpu].ctrl.reset_active();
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

    set_channel_irq(system, Port::Gpu, false);
    addr = hdr & 0xffffff;
    // }
    system.dma[Port::Gpu].maddr = addr;
    if addr & (1 << 23) != 0 {
        system.dma[Port::Gpu].ctrl.reset_active();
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
    // if !chan.ctrl.is_active() {
    //     return;
    // }
    let addr_inc = chan.addr_step();
    let block_size = chan.block_size();
    // let block_count = chan.block_count();

    let mut bytes = [0; 4];
    match chan.ctrl.get_direction() {
        Direction::ToRam => {
            // for _ in 0..block_count {
            for _ in 0..block_size {
                for byte in &mut bytes {
                    *byte = system.cdrom.read_data_fifo();
                }
                // let v = system.cdrom.read_data_fifo();
                let chan = &system.dma[Port::CdRom];
                system.store(chan.maddr & !3, u32::from_le_bytes(bytes));
                let chan = &mut system.dma[Port::CdRom];
                chan.maddr = chan.maddr.wrapping_add(addr_inc);
            }
            // set_channel_irq(system, Port::CdRom, false);
            // }
        }
        Direction::FromRam => {
            unreachable!("not possible")
        }
    };

    system.dma[Port::CdRom].ctrl.reset_active();
    // set_channel_irq(system, Port::CdRom, true);
}
fn do_spu(system: &mut System) -> u64 {
    let chan = &system.dma[Port::Spu];
    if system.dma[Port::Spu].block_count() == 0 {
        system.dma[Port::Spu].ctrl.reset_active();
        return 0;
    }
    // if !chan.ctrl.is_active() {
    //     return;
    // }
    let addr_inc = chan.addr_step();
    let block_size = chan.block_size();
    let block_count = chan.block_count();

    match chan.ctrl.get_direction() {
        Direction::ToRam => {
            // for _ in 0..block_count {
            for _ in 0..block_size {
                let v = system.spu.ram_read::<4>();
                let chan = &system.dma[Port::Spu];
                system.store(chan.maddr, v);
                let chan = &mut system.dma[Port::Spu];
                chan.maddr = chan.maddr.wrapping_add(addr_inc);
            }
            set_channel_irq(system, Port::Spu, false);
            // }
            system.dma[Port::Spu].dec_block_count();
        }
        Direction::FromRam => {
            // for _ in 0..block_count {
            for _ in 0..block_size {
                let chan = &system.dma[Port::Spu];
                let v = system.load::<u32>(chan.maddr);
                system.spu.ram_write::<4>(v);
                let chan = &mut system.dma[Port::Spu];
                chan.maddr = chan.maddr.wrapping_add(addr_inc);
            }
            set_channel_irq(system, Port::Spu, false);
            // }
            system.dma[Port::Spu].dec_block_count();
        }
    };

    if system.dma[Port::Spu].block_count() == 0 {
        system.dma[Port::Spu].ctrl.reset_active();
    }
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
    let transfer_len = chan.block_size() * chan.block_count();

    let mut addr = chan.maddr;

    for i in 0..transfer_len {
        let next_addr = (addr - 4) & 0xffffff;
        let hdr = if i == transfer_len - 1 {
            0xffffff
        } else {
            next_addr
        };
        system.store::<u32>(addr, hdr);
        addr = next_addr;
    }
    system.dma[Port::Otc].ctrl.reset_active();
    set_channel_irq(system, Port::Otc, true);
}

impl Dma {
    pub fn new() -> Dma {
        Dma {
            dpcr: Control(0x07654321),
            dicr: InterruptReg(0),
            channels: [
                Channel::new(),
                Channel::new(),
                Channel::new(),
                Channel::new(),
                Channel::new(),
                Channel::new(),
                Channel::new(),
            ],
            channels_in_priority_order: array::from_fn(|i| i),
            cpu_wait_cycles: 0,
            global_next_active_cycles: 0,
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

#[derive(Clone, Serialize, Deserialize)]
pub struct Channel {
    pub maddr: u32,
    ctrl: ChanControl,
    block: BlockCtrl,
    next_active_cycles: u64,
}
impl Channel {
    pub fn new() -> Channel {
        Channel {
            maddr: 0,
            ctrl: ChanControl(0),
            block: BlockCtrl { size: 0, count: 0 },
            next_active_cycles: 0,
        }
    }
    pub fn block_control(&self) -> u32 {
        let bs = self.block.size as u32;
        let bc = self.block.count as u32;
        (bc << 16) | bs
    }
    pub fn set_block_control(&mut self, value: u32) {
        self.block.size = value as u16;
        self.block.count = (value >> 16) as u16;
    }

    pub fn block_size(&self) -> u32 {
        if self.block.size == 0 {
            0x10000
        } else {
            self.block.size as u32
        }
    }

    pub fn addr_step(&self) -> u32 {
        if self.ctrl.addr_inc() {
            (-4_i32) as u32
        } else {
            4
        }
    }

    pub fn block_count(&self) -> u32 {
        match self.ctrl.sync_mode() {
            Sync::Burst => 1,
            Sync::Slice => self.block.count as u32,
            Sync::LinkedList => 0,
        }
    }

    pub fn dec_block_count(&mut self) {
        match self.ctrl.sync_mode() {
            Sync::Burst => panic!("impossible"),
            Sync::Slice => self.block.count = self.block.count.saturating_sub(1),
            Sync::LinkedList => panic!("impossible"),
        }
    }

    // pub fn transfer_size(&self) -> Option<u32> {
    //     let bs = self.block_size as u32;
    //     let bc = self.block_count as u32;
    //
    //     match self.sync {
    //         Sync::Manual => Some(bs),
    //         Sync::Request => Some(bc * bs),
    //         Sync::LinkedList => None
    //     }
    // }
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

#[derive(Clone, Copy, Serialize, Deserialize, Eq, PartialEq, Debug)]
pub enum Step {
    Increment = 0,
    Decrement = 1,
}

impl From<u8> for Step {
    fn from(value: u8) -> Self {
        match value {
            0 => Self::Increment,
            1 => Self::Decrement,
            _ => unreachable!(),
        }
    }
}

impl From<Step> for u8 {
    fn from(value: Step) -> Self {
        match value {
            Step::Increment => 0,
            Step::Decrement => 1,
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
