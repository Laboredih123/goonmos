use meowtonin::*;
use crate::{defines::{GASES_NAMES}, types::*};
use std::fmt::Write;

#[byond_fn]
pub fn set_panic_location(path: ByondValue) {
    panic::set_panic_output_folder(path.get_string().unwrap());
}

#[byond_fn]
pub fn initialize(maxx: ByondValue, maxy: ByondValue, maxz: ByondValue) -> ByondResult<()> {
    let maxx = maxx.get_number()? as usize;
    let maxy = maxy.get_number()? as usize;
    let maxz = maxz.get_number()? as usize;

    let lock = GOONMOS.lock().unwrap();
    lock.set_size(maxx, maxy);
    lock.set_zlevels(maxz);
    lock.initialize_zlevel_to_map(1);

    Ok(())
}

#[byond_fn]
pub fn get_gas(index: ByondValue, x: ByondValue, y: ByondValue, z: ByondValue) -> ByondResult<ByondValue> {
    let index = index.get_number()? as usize;
    let x = x.get_number()? as usize - 1;
    let y = y.get_number()? as usize - 1;
    let z = z.get_number()? as usize - 1;

    Ok(ByondValue::new_num(GOONMOS.lock().unwrap().get_gas_at_coords(index, x, y, z)))
}

#[byond_fn]
pub fn set_gas(value: ByondValue, index: ByondValue, x: ByondValue, y: ByondValue, z: ByondValue) -> ByondResult<()> {
    let value = value.get_number()?;
    let index = index.get_number()? as usize;
    let x = x.get_number()? as usize - 1;
    let y = y.get_number()? as usize - 1;
    let z = z.get_number()? as usize - 1;

    GOONMOS.lock().unwrap().set_gas_at_coords(value, index, x, y, z);
    Ok(())
}

#[byond_fn]
pub fn adjust_gas(value: ByondValue, index: ByondValue, x: ByondValue, y: ByondValue, z: ByondValue) -> ByondResult<()> {
    let value = value.get_number()?;
    let index = index.get_number()? as usize;
    let x = x.get_number()? as usize - 1;
    let y = y.get_number()? as usize - 1;
    let z = z.get_number()? as usize - 1;

    GOONMOS.lock().unwrap().adjust_gas_at_coords(value, index, x, y, z);
    Ok(())
}

#[byond_fn]
pub fn get_pressure(x: ByondValue, y: ByondValue, z: ByondValue) -> ByondResult<ByondValue> {
    let x = x.get_number()? as usize - 1;
    let y = y.get_number()? as usize - 1;
    let z = z.get_number()? as usize - 1;

    Ok(ByondValue::new_num(GOONMOS.lock().unwrap().get_pressure_at_coords(x, y, z)))
}

#[byond_fn]
pub fn set_temperature(value: ByondValue, x: ByondValue, y: ByondValue, z: ByondValue) -> ByondResult<()> {
    let value = value.get_number()?;
    let x = x.get_number()? as usize - 1;
    let y = y.get_number()? as usize - 1;
    let z = z.get_number()? as usize - 1;

    GOONMOS.lock().unwrap().set_temperature_at_coords(value, x, y, z);
    Ok(())
}

#[byond_fn]
pub fn get_temperature(x: ByondValue, y: ByondValue, z: ByondValue) -> ByondResult<ByondValue> {
    let x = x.get_number()? as usize - 1;
    let y = y.get_number()? as usize - 1;
    let z = z.get_number()? as usize - 1;

    Ok(ByondValue::new_num(GOONMOS.lock().unwrap().get_temperature_at_coords(x, y, z)))
}

#[byond_fn]
pub fn get_energy(x: ByondValue, y: ByondValue, z: ByondValue) -> ByondResult<ByondValue> {
    let x = x.get_number()? as usize - 1;
    let y = y.get_number()? as usize - 1;
    let z = z.get_number()? as usize - 1;

    Ok(ByondValue::new_num(GOONMOS.lock().unwrap().get_thermal_energy_at_coords(x, y, z)))
}

#[byond_fn]
pub fn infodump(x: ByondValue, y: ByondValue, z: ByondValue) -> ByondResult<ByondValue> {
    let x = x.get_number()? as usize - 1;
    let y = y.get_number()? as usize - 1;
    let z = z.get_number()? as usize - 1;

    let mixture = GOONMOS.lock().unwrap().clone_tile_at_coords(x, y, z);
    let mut result = String::new();
    GASES_NAMES.iter().enumerate().for_each(|(idx, name)| {
        let gas = mixture.gas.get_gas_by_index(idx);
        writeln!(&mut result, "{name} : {gas}").unwrap();
    });
    let moles = mixture.gas.moles();
    writeln!(&mut result, "moles : {moles}").unwrap();
    let temperature = mixture.get_temperature();
    writeln!(&mut result, "temperature : {temperature}").unwrap();
    let pressure = mixture.pressure();
    writeln!(&mut result, "pressure : {pressure}").unwrap();
    let heat_capacity = mixture.heat_capacity();
    writeln!(&mut result, "heat capacity : {heat_capacity}").unwrap();
    let thermal_energy = mixture.get_thermal_energy();
    writeln!(&mut result, "thermal energy : {thermal_energy}").unwrap();

    Ok(ByondValue::new_string(result))
}

#[byond_fn]
pub fn tick() -> ByondResult<ByondValue> {
    let time = std::time::Instant::now();
    GOONMOS.lock().unwrap().process_world();
    Ok(ByondValue::new_num(time.elapsed().as_secs_f32()))
}