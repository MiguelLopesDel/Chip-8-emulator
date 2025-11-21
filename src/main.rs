use minifb::{Key, Window, WindowOptions};
use rand::random;
use std::fs;
use std::time::{Duration, Instant};

const MEMORY_SIZE: usize = 4096;
const REGISTER_COUNT: usize = 16;
const STACK_SIZE: usize = 16;
const DISPLAY_WIDTH: usize = 64;
const DISPLAY_HEIGHT: usize = 32;
const DISPLAY_SIZE: usize = DISPLAY_WIDTH * DISPLAY_HEIGHT;
const PROGRAM_START: usize = 0x200;

const CPU_HZ: u32 = 700;
const TIMER_HZ: u32 = 60;
const RENDER_HZ: u32 = 60;

const SCALE_FACTOR: usize = 6;
const DEBUG_LOGS_PER_RENDER: usize = 32;

const FONTSET: [u8; 80] = [
    0xF0, 0x90, 0x90, 0x90, 0xF0, // 0
    0x20, 0x60, 0x20, 0x20, 0x70, // 1
    0xF0, 0x10, 0xF0, 0x80, 0xF0, // 2
    0xF0, 0x10, 0xF0, 0x10, 0xF0, // 3
    0x90, 0x90, 0xF0, 0x10, 0x10, // 4
    0xF0, 0x80, 0xF0, 0x10, 0xF0, // 5
    0xF0, 0x80, 0xF0, 0x90, 0xF0, // 6
    0xF0, 0x10, 0x20, 0x40, 0x40, // 7
    0xF0, 0x90, 0xF0, 0x90, 0xF0, // 8
    0xF0, 0x90, 0xF0, 0x10, 0xF0, // 9
    0xF0, 0x90, 0xF0, 0x90, 0x90, // A
    0xE0, 0x90, 0xE0, 0x90, 0xE0, // B
    0xF0, 0x80, 0x80, 0x80, 0xF0, // C
    0xE0, 0x90, 0x90, 0x90, 0xE0, // D
    0xF0, 0x80, 0xF0, 0x80, 0xF0, // E
    0xF0, 0x80, 0xF0, 0x80, 0x80, // F
];

struct Chip8 {
    memory: [u8; MEMORY_SIZE],
    v: [u8; REGISTER_COUNT],
    i: u16,
    pc: u16,
    sp: u8,
    stack: [u16; STACK_SIZE],
    display: [bool; DISPLAY_SIZE],
    keypad: [bool; REGISTER_COUNT],
    delay_timer: u8,
    sound_timer: u8,
    debug_cycles: usize,
    schip_mode: bool,
    debug_mode: bool,
    debug_budget: usize,
}

impl Chip8 {
    fn new() -> Self {
        Self {
            memory: [0; MEMORY_SIZE],
            v: [0; REGISTER_COUNT],
            i: 0,
            pc: PROGRAM_START as u16,
            sp: 0,
            stack: [0; STACK_SIZE],
            display: [false; DISPLAY_SIZE],
            keypad: [false; REGISTER_COUNT],
            delay_timer: 0,
            sound_timer: 0,
            debug_cycles: 0,
            schip_mode: false,
            debug_mode: false,
            debug_budget: 0,
        }
    }

    fn toggle_debug_mode(&mut self) {
        self.debug_mode = !self.debug_mode;
        self.refresh_debug_budget();
        println!("Debug mode {}", if self.debug_mode { "ON" } else { "OFF" });
    }

    fn refresh_debug_budget(&mut self) {
        self.debug_budget = if self.debug_mode {
            DEBUG_LOGS_PER_RENDER
        } else {
            0
        };
    }

    fn load_fontset(&mut self) {
        self.memory[..FONTSET.len()].copy_from_slice(&FONTSET);
    }

    fn advance_pc(&mut self) {
        self.pc = self.pc.wrapping_add(2);
    }

    fn clear_display(&mut self) {
        self.display.fill(false);
        self.advance_pc();
    }

    fn return_from_subroutine(&mut self) {
        self.sp = self.sp.wrapping_sub(1);
        self.pc = self.stack[self.sp as usize];
    }

    fn call_subroutine(&mut self, address: u16) {
        self.stack[self.sp as usize] = self.pc.wrapping_add(2);
        self.sp = self.sp.wrapping_add(1);
        self.pc = address;
    }

    fn jump(&mut self, address: u16) {
        self.pc = address;
    }

    fn skip_if_equal_byte(&mut self, register: usize, value: u8) {
        self.advance_if(self.v[register] == value);
    }

    fn skip_if_not_equal_byte(&mut self, register: usize, value: u8) {
        self.advance_if(self.v[register] != value);
    }

    fn skip_if_registers_equal(&mut self, x: usize, y: usize) {
        self.advance_if(self.v[x] == self.v[y]);
    }

    fn skip_if_registers_not_equal(&mut self, x: usize, y: usize) {
        self.advance_if(self.v[x] != self.v[y]);
    }

    fn advance_if(&mut self, condition: bool) {
        self.pc = self
            .pc
            .wrapping_add(if condition { 4 } else { 2 });
    }

    fn load_byte(&mut self, register: usize, value: u8) {
        self.v[register] = value;
        self.advance_pc();
    }

    fn add_byte(&mut self, register: usize, value: u8) {
        self.v[register] = self.v[register].wrapping_add(value);
        self.advance_pc();
    }

    fn load_register(&mut self, x: usize, y: usize) {
        self.v[x] = self.v[y];
        self.advance_pc();
    }

    fn bitwise_or(&mut self, x: usize, y: usize) {
        self.v[x] |= self.v[y];
        self.v[0xf] = 0;
        self.advance_pc();
    }

    fn bitwise_and(&mut self, x: usize, y: usize) {
        self.v[x] &= self.v[y];
        self.v[0xf] = 0;
        self.advance_pc();
    }

    fn bitwise_xor(&mut self, x: usize, y: usize) {
        self.v[x] ^= self.v[y];
        self.v[0xf] = 0;
        self.advance_pc();
    }

    fn add_registers(&mut self, x: usize, y: usize) {
        let (result, carry) = self.v[x].overflowing_add(self.v[y]);
        self.v[x] = result;
        self.v[0xF] = carry as u8;
        self.advance_pc();
    }

    fn subtract_registers(&mut self, x: usize, y: usize) {
        let (result, borrow) = self.v[x].overflowing_sub(self.v[y]);
        self.v[x] = result;
        self.v[0xF] = (!borrow) as u8;
        self.advance_pc();
    }

    fn reverse_subtract(&mut self, x: usize, y: usize) {
        let (result, borrow) = self.v[y].overflowing_sub(self.v[x]);
        self.v[x] = result;
        self.v[0xF] = (!borrow) as u8;
        self.advance_pc();
    }

    fn shift_right_with_flag(&mut self, x: usize, y: usize) {
        self.v[x] = self.v[y];
        let lsb = self.v[x] & 0x1;
        self.v[x] >>= 1;
        self.v[0xF] = lsb;
        self.advance_pc();
    }

    fn shift_left_with_flag(&mut self, x: usize, y: usize) {
        self.v[x] = self.v[y];
        let msb = (self.v[x] & 0x80) >> 7;
        self.v[x] <<= 1;
        self.v[0xF] = msb;
        self.advance_pc();
    }

    fn load_i(&mut self, address: u16) {
        self.i = address;
        self.advance_pc();
    }

    fn jump_with_offset(&mut self, address: u16) {
        self.pc = address + self.v[0] as u16;
    }

    fn random_and(&mut self, register: usize, mask: u8) {
        self.v[register] = random::<u8>() & mask;
        self.advance_pc();
    }

    fn draw_sprite(&mut self, x: usize, y: usize, rows: u8) {
        self.v[0xF] = 0;
        let x_pos = self.v[x] as usize % DISPLAY_WIDTH;
        let y_pos = self.v[y] as usize % DISPLAY_HEIGHT;

        for row in 0..rows as usize {
            let dy = y_pos + row;
            if dy>= DISPLAY_HEIGHT{
                break;
            }

            let sprite_byte = self.memory[self.i as usize + row];
            for bit in 0..8 {
                if sprite_byte & (0x80 >> bit) != 0 {
                    let dx = (x_pos + bit);

                    if dx>= DISPLAY_WIDTH{
                        continue;
                    }

                    let dy = (y_pos + row);
                    let index = dy * DISPLAY_WIDTH + dx;
                    let prev = self.display[index];
                    self.display[index] ^= true;
                    if prev && !self.display[index] {
                        self.v[0xF] = 1;
                    }
                }
            }
        }

        self.advance_pc();
    }

    fn skip_if_key_pressed(&mut self, x: usize) {
        let key = (self.v[x] & 0x0F) as usize;
        let pressed = self.keypad.get(key).copied().unwrap_or(false);
        self.advance_if(pressed);
    }

    fn skip_if_key_not_pressed(&mut self, x: usize) {
        let key = (self.v[x] & 0x0F) as usize;
        let pressed = self.keypad.get(key).copied().unwrap_or(false);
        self.advance_if(!pressed);
    }

    fn load_delay_timer(&mut self, x: usize) {
        self.v[x] = self.delay_timer;
        self.advance_pc();
    }

    fn wait_for_key(&mut self, x: usize) {
        if let Some((key, true)) = self
            .keypad
            .iter()
            .enumerate()
            .find(|(_, pressed)| **pressed)
        {
            self.v[x] = key as u8;
            self.advance_pc();
        }
    }

    fn set_delay_timer(&mut self, x: usize) {
        self.delay_timer = self.v[x];
        self.advance_pc();
    }

    fn set_sound_timer(&mut self, x: usize) {
        self.sound_timer = self.v[x];
        self.advance_pc();
    }

    fn add_to_i(&mut self, x: usize) {
        let sum = self.i as u32 + self.v[x] as u32;
        self.v[0xF] = if sum > 0x0FFF { 1 } else { 0 };
        self.i = (sum & 0x0FFF) as u16;
        self.advance_pc();
    }

    fn load_sprite_address(&mut self, x: usize) {
        self.i = (self.v[x] as u16) * 5;
        self.advance_pc();
    }

    fn store_bcd(&mut self, x: usize) {
        let vx = self.v[x];
        self.memory[self.i as usize] = vx / 100;
        self.memory[self.i as usize + 1] = (vx / 10) % 10;
        self.memory[self.i as usize + 2] = vx % 10;
        self.advance_pc();
    }

    fn store_registers(&mut self, x: usize) {
        for offset in 0..=x {
            self.memory[self.i as usize + offset] = self.v[offset];
        }
        self.i = self.i.wrapping_add((x + 1) as u16);
        self.advance_pc();
    }

    fn load_registers(&mut self, x: usize) {
        for offset in 0..=x {
            self.v[offset] = self.memory[self.i as usize + offset];
        }
        self.i = self.i.wrapping_add((x + 1) as u16);
        self.advance_pc();
    }

    fn scroll_down(&mut self, lines: u8) {
        let rows = (lines as usize).min(DISPLAY_HEIGHT);
        if rows == 0 {
            self.advance_pc();
            return;
        }

        for y in (rows..DISPLAY_HEIGHT).rev() {
            let src = (y - rows) * DISPLAY_WIDTH;
            let dst = y * DISPLAY_WIDTH;
            self.display.copy_within(src..src + DISPLAY_WIDTH, dst);
        }

        for y in 0..rows {
            let start = y * DISPLAY_WIDTH;
            let end = start + DISPLAY_WIDTH;
            self.display[start..end].fill(false);
        }

        self.advance_pc();
    }

    fn scroll_right_4(&mut self) {
        for y in 0..DISPLAY_HEIGHT {
            for x in (4..DISPLAY_WIDTH).rev() {
                let src = y * DISPLAY_WIDTH + (x - 4);
                let dst = y * DISPLAY_WIDTH + x;
                self.display[dst] = self.display[src];
            }
            for x in 0..4 {
                self.display[y * DISPLAY_WIDTH + x] = false;
            }
        }
        self.advance_pc();
    }

    fn scroll_left_4(&mut self) {
        for y in 0..DISPLAY_HEIGHT {
            for x in 0..DISPLAY_WIDTH - 4 {
                let src = y * DISPLAY_WIDTH + (x + 4);
                let dst = y * DISPLAY_WIDTH + x;
                self.display[dst] = self.display[src];
            }
            for x in DISPLAY_WIDTH - 4..DISPLAY_WIDTH {
                self.display[y * DISPLAY_WIDTH + x] = false;
            }
        }
        self.advance_pc();
    }

    fn emulate_cycle(&mut self) {
        let opcode = ((self.memory[self.pc as usize] as u16) << 8)
            | self.memory[self.pc as usize + 1] as u16;

        if self.debug_mode && self.debug_budget > 0 {
            println!(
                "[DBG] PC=0x{:03X} OPCODE=0x{:04X} I=0x{:03X} DT={} ST={}",
                self.pc, opcode, self.i, self.delay_timer, self.sound_timer
            );
            self.debug_budget = self.debug_budget.saturating_sub(1);
        }

        if self.debug_cycles > 0 {
            println!("DEBUG: PC=0x{:03X} OPCODE=0x{:04X}", self.pc, opcode);
            self.debug_cycles -= 1;
        }

        let x = ((opcode & 0x0F00) >> 8) as usize;
        let y = ((opcode & 0x00F0) >> 4) as usize;
        let n = (opcode & 0x000F) as u8;
        let nn = (opcode & 0x00FF) as u8;
        let nnn = opcode & 0x0FFF;

        match opcode & 0xF000 {
            0x0000 => match opcode & 0x00FF {
                0x00E0 => self.clear_display(),
                0x00EE => self.return_from_subroutine(),
                0x00FB => self.scroll_right_4(),
                0x00FC => self.scroll_left_4(),
                0x00FD => {
                    println!("SCHIP: 00FD encountered, stopping execution");
                    self.pc = 0;
                }
                0x00FE => {
                    self.schip_mode = false;
                    self.advance_pc();
                }
                0x00FF => {
                    self.schip_mode = true;
                    self.advance_pc();
                }
                code if (code & 0xF0) == 0xC0 => self.scroll_down((code & 0x0F) as u8),
                _ => {
                    eprintln!(
                        "Opcode 0x{:04X} não suportado em PC=0x{:03X} — avançando",
                        opcode, self.pc
                    );
                    self.advance_pc();
                }
            },
            0x1000 => self.jump(nnn),
            0x2000 => self.call_subroutine(nnn),
            0x3000 => self.skip_if_equal_byte(x, nn),
            0x4000 => self.skip_if_not_equal_byte(x, nn),
            0x5000 => self.skip_if_registers_equal(x, y),
            0x6000 => self.load_byte(x, nn),
            0x7000 => self.add_byte(x, nn),
            0x8000 => match opcode & 0x000F {
                0x0000 => self.load_register(x, y),
                0x0001 => self.bitwise_or(x, y),
                0x0002 => self.bitwise_and(x, y),
                0x0003 => self.bitwise_xor(x, y),
                0x0004 => self.add_registers(x, y),
                0x0005 => self.subtract_registers(x, y),
                0x0006 => self.shift_right_with_flag(x,y),
                0x0007 => self.reverse_subtract(x, y),
                0x000E => self.shift_left_with_flag(x, y),
                _ => {
                    eprintln!(
                        "Opcode 0x{:04X} não suportado em PC=0x{:03X} — avançando",
                        opcode, self.pc
                    );
                    self.advance_pc();
                }
            },
            0x9000 => self.skip_if_registers_not_equal(x, y),
            0xA000 => self.load_i(nnn),
            0xB000 => self.jump_with_offset(nnn),
            0xC000 => self.random_and(x, nn),
            0xD000 => self.draw_sprite(x, y, n),
            0xE000 => match opcode & 0x00FF {
                0x009E => self.skip_if_key_pressed(x),
                0x00A1 => self.skip_if_key_not_pressed(x),
                _ => {
                    eprintln!(
                        "Opcode 0x{:04X} não suportado em PC=0x{:03X} — avançando",
                        opcode, self.pc
                    );
                    self.advance_pc();
                }
            },
            0xF000 => match opcode & 0x00FF {
                0x0007 => self.load_delay_timer(x),
                0x000A => self.wait_for_key(x),
                0x0015 => self.set_delay_timer(x),
                0x0018 => self.set_sound_timer(x),
                0x001E => self.add_to_i(x),
                0x0029 => self.load_sprite_address(x),
                0x0033 => self.store_bcd(x),
                0x0055 => self.store_registers(x),
                0x0065 => self.load_registers(x),
                _ => {
                    eprintln!(
                        "Opcode 0x{:04X} não suportado em PC=0x{:03X} — avançando",
                        opcode, self.pc
                    );
                    self.advance_pc();
                }
            },
            _ => {
                eprintln!(
                    "Opcode 0x{:04X} desconhecido em PC=0x{:03X} — avançando",
                    opcode, self.pc
                );
                self.advance_pc();
            }
        }
    }

    fn load_rom(&mut self, path: &str) -> Result<(), String> {
        let rom = fs::read(path).map_err(|e| format!("Falha ao ler rom '{}': {}", path, e))?;
        if PROGRAM_START + rom.len() > MEMORY_SIZE {
            return Err(format!(
                "Rom grande demais: {} bytes (máximo {})",
                rom.len(),
                MEMORY_SIZE - PROGRAM_START
            ));
        }
        self.memory[PROGRAM_START..PROGRAM_START + rom.len()].copy_from_slice(&rom);
        println!(
            "ROM carregada: '{}' ({} bytes) -> memória[0x{:03X}..0x{:03X}]",
            path,
            rom.len(),
            PROGRAM_START,
            PROGRAM_START + rom.len()
        );
        Ok(())
    }

    fn tick_timers(&mut self) {
        if self.delay_timer > 0 {
            self.delay_timer = self.delay_timer.saturating_sub(1);
        }
        if self.sound_timer > 0 {
            self.sound_timer = self.sound_timer.saturating_sub(1);
        }
    }
}

fn draw_scaled_frame(
    chip8: &Chip8,
    framebuffer: &mut [u32],
    scaled_buffer: &mut [u32],
    width: usize,
    height: usize,
    scale: usize,
) {
    for idx in 0..DISPLAY_SIZE {
        framebuffer[idx] = if chip8.display[idx] {
            0xFFFFFFFF
        } else {
            0xFF000000
        };
    }

    let scaled_width = width * scale;
    for y in 0..height {
        for x in 0..width {
            let color = framebuffer[y * width + x];
            for dy in 0..scale {
                let dst_y = y * scale + dy;
                let row_start = dst_y * scaled_width;
                for dx in 0..scale {
                    let dst_x = x * scale + dx;
                    scaled_buffer[row_start + dst_x] = color;
                }
            }
        }
    }
}

fn main() {
    let mut chip8 = Chip8::new();
    chip8.load_fontset();

    const ROM_PATH: &str = "/home/miguell/Projetos/chip8-rs/5-quirks.ch8";
    // const ROM_PATH: &str = "/home/miguell/Projetos/chip8-rs/superpong.ch8";
    if let Err(err) = chip8.load_rom(ROM_PATH) {
        eprintln!("Erro ao carregar ROM: {}", err);
        return;
    }

    println!("CHIP-8 inicializado! PC: 0x{:03X}", chip8.pc);

    let width = DISPLAY_WIDTH;
    let height = DISPLAY_HEIGHT;
    let window_width = width * SCALE_FACTOR;
    let window_height = height * SCALE_FACTOR;

    let mut window = match Window::new(
        "CHIP-8 (debug)",
        window_width,
        window_height,
        WindowOptions {
            resize: false,
            ..WindowOptions::default()
        },
    ) {
        Ok(win) => win,
        Err(err) => {
            eprintln!("Falha ao criar janela: {}", err);
            return;
        }
    };
    window.limit_update_rate(None);

    let keymap = [
        Key::X,
        Key::Key1,
        Key::Key2,
        Key::Key3,
        Key::Q,
        Key::W,
        Key::E,
        Key::Z,
        Key::S,
        Key::D,
        Key::A,
        Key::C,
        Key::Key4,
        Key::R,
        Key::F,
        Key::V,
    ];

    let mut previous_keys = [false; REGISTER_COUNT];
    let mut prev_tab = false;

    let mut framebuffer = vec![0u32; DISPLAY_SIZE];
    let mut scaled_buffer = vec![0u32; window_width * window_height];
    draw_scaled_frame(
        &chip8,
        &mut framebuffer,
        &mut scaled_buffer,
        width,
        height,
        SCALE_FACTOR,
    );

    let cpu_interval = Duration::from_secs_f64(1.0 / CPU_HZ as f64);
    let timer_interval = Duration::from_secs_f64(1.0 / TIMER_HZ as f64);
    let render_interval = Duration::from_secs_f64(1.0 / RENDER_HZ as f64);

    let mut next_cpu_tick = Instant::now();
    let mut next_timer_tick = Instant::now();
    let mut next_render_tick = Instant::now();

    while window.is_open() {
        let now = Instant::now();

        while now >= next_cpu_tick {
            chip8.emulate_cycle();
            next_cpu_tick += cpu_interval;
        }

        while now >= next_timer_tick {
            chip8.tick_timers();
            next_timer_tick += timer_interval;
        }

        let mut should_render = false;
        while now >= next_render_tick {
            should_render = true;
            next_render_tick += render_interval;
        }

        if should_render {
            if chip8.debug_mode {
                chip8.refresh_debug_budget();
            }
            draw_scaled_frame(
                &chip8,
                &mut framebuffer,
                &mut scaled_buffer,
                width,
                height,
                SCALE_FACTOR,
            );
        }

        if let Err(err) =
            window.update_with_buffer(&scaled_buffer, window_width, window_height)
        {
            eprintln!("Erro ao atualizar janela: {}", err);
            break;
        }

        let tab_down = window.is_key_down(Key::Tab);
        if tab_down && !prev_tab {
            chip8.toggle_debug_mode();
        }
        prev_tab = tab_down;

        for (index, key) in keymap.iter().enumerate() {
            let down = window.is_key_down(*key);
            if down && !previous_keys[index] {
                println!("Tecla CHIP-8 pressionada: 0x{:X}", index);
            }
            chip8.keypad[index] = down;
            previous_keys[index] = down;
        }

        if window.is_key_down(Key::Escape) {
            break;
        }
    }
}