use meowtonin::*;
use crate::{defines::GAS_COUNT, world::*};

#[byond_fn]
pub fn set_panic_location(path: ByondValue) {
    panic::set_panic_output_folder(path.get_string().unwrap());
}

#[byond_fn]
pub fn initialize(maxx: ByondValue, maxy: ByondValue, maxz: ByondValue) -> ByondResult<()> {
    // we are guaranteed to be on the main thread in any api call since byond itself is singlethreaded
    unsafe { std::env::set_var("RUST_BACKTRACE", "1") };
    let maxx = maxx.get_number()? as usize;
    let maxy = maxy.get_number()? as usize;
    let maxz = maxz.get_number()? as usize;

    let lock = GOONMOS.write().unwrap_or_else(|mut e| {
        //kill fuckin everything, we starting over
        **e.get_mut() = World::new();
        GOONMOS.clear_poison();
        e.into_inner()
    });
    
    lock.set_size(maxx, maxy);
    lock.set_zlevels(maxz);

    Ok(())
}

#[byond_fn]
pub fn initialize_all_zlevels() -> f32 {
    let lock = GOONMOS.read().unwrap();
    let time = std::time::Instant::now();
    lock.initialize_all_zlevels_to_map();
    time.elapsed().as_micros() as f32
}

#[byond_fn]
pub fn set_wall(wall: ByondValue, x: ByondValue, y: ByondValue, z: ByondValue) -> ByondResult<()> {
    let wall = wall.get_number()? as usize != 0;
    let x = x.get_number()? as usize - 1;
    let y = y.get_number()? as usize - 1;
    let z = z.get_number()? as usize - 1;

    let lock = GOONMOS.read().unwrap();
    lock.set_wall_at_coords(x, y, z, wall);

    Ok(())
}

#[byond_fn]
pub fn get_gas(index: ByondValue, x: ByondValue, y: ByondValue, z: ByondValue) -> ByondResult<f32> {
    let index = index.get_number()? as usize;
    let x = x.get_number()? as usize - 1;
    let y = y.get_number()? as usize - 1;
    let z = z.get_number()? as usize - 1;

    Ok(GOONMOS.read().unwrap().get_gas_at_coords(index, x, y, z))
}

#[byond_fn]
pub fn set_gas(value: ByondValue, index: ByondValue, x: ByondValue, y: ByondValue, z: ByondValue) -> ByondResult<()> {
    let value = value.get_number()?;
    let index = index.get_number()? as usize;
    let x = x.get_number()? as usize - 1;
    let y = y.get_number()? as usize - 1;
    let z = z.get_number()? as usize - 1;

    GOONMOS.read().unwrap().set_gas_at_coords(value, index, x, y, z);
    Ok(())
}

#[byond_fn]
pub fn adjust_gas(value: ByondValue, index: ByondValue, x: ByondValue, y: ByondValue, z: ByondValue) -> ByondResult<()> {
    let value = value.get_number()?;
    let index = index.get_number()? as usize;
    let x = x.get_number()? as usize - 1;
    let y = y.get_number()? as usize - 1;
    let z = z.get_number()? as usize - 1;

    GOONMOS.read().unwrap().adjust_gas_at_coords(value, index, x, y, z);
    Ok(())
}

#[byond_fn]
pub fn get_pressure(x: ByondValue, y: ByondValue, z: ByondValue) -> ByondResult<f32> {
    let x = x.get_number()? as usize - 1;
    let y = y.get_number()? as usize - 1;
    let z = z.get_number()? as usize - 1;

    Ok(GOONMOS.read().unwrap().get_pressure_at_coords(x, y, z))
}

#[byond_fn]
pub fn set_temperature(value: ByondValue, x: ByondValue, y: ByondValue, z: ByondValue) -> ByondResult<()> {
    let value = value.get_number()?;
    let x = x.get_number()? as usize - 1;
    let y = y.get_number()? as usize - 1;
    let z = z.get_number()? as usize - 1;

    GOONMOS.read().unwrap().set_temperature_at_coords(value, x, y, z);
    Ok(())
}

#[byond_fn]
pub fn get_temperature(x: ByondValue, y: ByondValue, z: ByondValue) -> ByondResult<f32> {
    let x = x.get_number()? as usize - 1;
    let y = y.get_number()? as usize - 1;
    let z = z.get_number()? as usize - 1;

    Ok(GOONMOS.read().unwrap().get_temperature_at_coords(x, y, z))
}

#[byond_fn]
pub fn get_energy(x: ByondValue, y: ByondValue, z: ByondValue) -> ByondResult<f32> {
    let x = x.get_number()? as usize - 1;
    let y = y.get_number()? as usize - 1;
    let z = z.get_number()? as usize - 1;

    Ok(GOONMOS.read().unwrap().get_thermal_energy_at_coords(x, y, z))
}

#[byond_fn]
pub fn get_tile_info(x: ByondValue, y: ByondValue, z: ByondValue) -> ByondResult<Vec<f32>> {
    let x = x.get_number()? as usize - 1;
    let y = y.get_number()? as usize - 1;
    let z = z.get_number()? as usize - 1;

    let mut info: Vec<f32> = Vec::new();
    let tile = GOONMOS.read().unwrap().clone_tile_at_coords(x, y, z);
    (0..GAS_COUNT).for_each(|idx| info.push(tile.gas.get_gas(idx)));
    info.push(tile.heat_capacity());
    info.push(tile.get_temperature());
    info.push(tile.sharing_coefficent.get());
    info.push(tile.pressure());
    info.push(tile.get_thermal_energy());
    info.push(tile.conduction_coefficient.get() as f32);

    Ok(info)
}

#[byond_fn]
pub fn tick() -> f32 {
    let time = std::time::Instant::now();
    GOONMOS.read().unwrap().process_world();
    time.elapsed().as_micros() as f32 / 1000.0
}