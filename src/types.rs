use atomic_float::AtomicF32;
use grid::Grid;
use meowtonin::{ByondXYZ};
use meowtonin::misc::{block};
use rayon::prelude::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};
use std::sync::Mutex;

use crate::defines::*;

#[derive(Default, Debug)]
pub(crate) struct GasMixtureDelta {
	pub(crate) gases: [AtomicF32; GAS_COUNT],
	pub(crate) thermal_energy: AtomicF32,
}

impl GasMixtureDelta {
	pub(crate) fn add(&self, adder: &GasMixtureDelta) {
		(0..GAS_COUNT).for_each(|i| {
			let current = self.gases[i].load(Relaxed);
			self.gases[i].store(current + adder.gases[i].load(Relaxed), Relaxed);
		});

		let current = self.thermal_energy.load(Relaxed);
		self.thermal_energy.store(current + adder.thermal_energy.load(Relaxed), Relaxed);
	}

	pub(crate) fn subtract(&self, adder: &GasMixtureDelta) {
		(0..GAS_COUNT).for_each(|i| {
			let current = self.gases[i].load(Relaxed);
			self.gases[i].store(current - adder.gases[i].load(Relaxed), Relaxed);
		});

		let current = self.thermal_energy.load(Relaxed);
		self.thermal_energy.store(current - adder.thermal_energy.load(Relaxed), Relaxed);
	}
}

#[derive(Default, Debug)]
pub(crate) struct GasMixture {
	gases: [AtomicF32; GAS_COUNT],
	heat_capacity: AtomicF32,
	moles: AtomicF32,
	recalculate: AtomicBool,
}

impl GasMixture {
	pub(crate) fn get_gas(&self, index: usize) -> f32 {
		self.gases[index].load(Relaxed).max(0.0)
	}
	
	pub(crate) fn set_gas(&self, index: usize, value: f32) {
		let value = if value < ATMOS_EPSILON { 0.0 } else {value};
		self.recalculate.store(true, Relaxed);
		self.gases[index].store(value.max(0.0), Relaxed);
	}

	pub(crate) fn adjust_gas(&self, index: usize, value: f32) {
		let current = self.gases[index].load(Relaxed);
		let value = if value.abs() < ATMOS_EPSILON { return } else {value};
		self.recalculate.store(true, Relaxed);
		self.set_gas(index, current + value);
	}

	pub(crate) fn refresh_cache(&self) {
		let mut moles_sum = 0.0;
		let mut heat_capacity_sum = 0.0;
		self.gases.iter().zip(SPECIFIC_HEATS).for_each(|(moles, heat_capacity)| {
			moles_sum += moles.load(Relaxed);
			heat_capacity_sum += moles.load(Relaxed) * heat_capacity;
		});
		self.moles.store(moles_sum, Relaxed);
		self.heat_capacity.store(heat_capacity_sum, Relaxed);
		self.recalculate.store(false, Relaxed);
	}

	pub(crate) fn moles(&self) -> f32 {
		if self.recalculate.load(Relaxed) {
			self.refresh_cache();
		}
		self.moles.load(Relaxed)
	}

	pub(crate) fn heat_capacity(&self) -> f32 {
		if self.recalculate.load(Relaxed) {
			self.refresh_cache();
		}
		self.heat_capacity.load(Relaxed).max(0.0)
	}
}

impl Clone for GasMixture {
	fn clone(&self) -> Self {
		let mixture = GasMixture::default();
		mixture.gases.iter().zip(&self.gases)
		.for_each(|(clone, us)| {
			clone.store(us.load(Relaxed), Relaxed);
		});
		mixture.moles.store(self.moles(), Relaxed);
		mixture.heat_capacity.store(self.heat_capacity(), Relaxed);
		mixture
	}
}


/////////////////////////////////////////////////////////////////////////////////


#[derive(Default, Debug, Clone, PartialEq)]
pub(crate) enum TileStatus {
	#[default]
	/// Open tile
	Normal,
	/// Constantly shares with an environment
	Exposed(usize),
	/// Does not change, is able to transfer to others
	Immutable,
	/// Pure obstacle, shares NOTHIN
	Sealed,
}

#[derive(Default, Debug)]
pub(crate) struct Tile {
	pub(crate) gas: GasMixture,
	pub(crate) status: TileStatus,
	pub(crate) heat_capacity: AtomicF32,
	pub(crate) thermal_energy: AtomicF32,
}


impl Clone for Tile {
	fn clone(&self) -> Tile {
		Tile {
			gas: self.gas.clone(),
			status: self.status.clone(),
			heat_capacity: AtomicF32::from(self.heat_capacity.load(Relaxed)),
			thermal_energy: AtomicF32::from(self.thermal_energy.load(Relaxed)),
		}
	}
}

impl Tile {
	pub(crate) fn heat_capacity(&self) -> f32 {
		self.heat_capacity.load(Relaxed).max(0.0) + self.gas.heat_capacity()
	}

	pub(crate) fn get_thermal_energy(&self) -> f32 {
		self.thermal_energy.load(Relaxed).max(0.0)
	}

	pub(crate) fn change_thermal_energy(&self, value: f32) {
		self.thermal_energy.store(self.get_thermal_energy() + value, Relaxed);
	}

	pub(crate) fn get_temperature(&self) -> f32 {
		self.get_thermal_energy() / self.heat_capacity()
	}

	pub(crate) fn set_temperature(&self, value: f32) {
		self.thermal_energy.store(value * self.heat_capacity(), Relaxed);
	}

	pub(crate) fn pressure(&self) -> f32 {
		(self.gas.moles() * IDEAL_GAS_CONSTANT * self.get_temperature()) / CELL_VOLUME
	}

	pub(crate) fn share(&self, sharer: &Tile, our_coeff: f32, sharer_coeff: f32) -> GasMixtureDelta {
		let return_tile = GasMixtureDelta::default();
		let mut deltas: [f32; GAS_COUNT] = [0.0; GAS_COUNT];
		(0..GAS_COUNT).for_each(|i| {
			let delta = self.gas.get_gas(i) - sharer.gas.get_gas(i);
			deltas[i] = if delta.signum() > 0.0 { delta * our_coeff } else { delta * sharer_coeff };
		});

		(0..GAS_COUNT).for_each(|i| {
			return_tile.gases[i].store(deltas[i], Relaxed);
		});

		let mut exchange_energy = 0.0;
		if (self.get_temperature() - sharer.get_temperature()).abs() > MINIMUM_TEMPERATURE_DELTA_TO_CONSIDER {
			let self_temp = self.get_temperature();
			let sharer_temp = sharer.get_temperature();
			let partial_heat_capacities: Vec<f32> = deltas
				.iter()
				.zip(SPECIFIC_HEATS)
				.map(|(moles, specific_heat)| {
				moles * specific_heat
			}).collect();
			exchange_energy += partial_heat_capacities.iter().map(|heat_capacity| {
				heat_capacity * if heat_capacity.signum() > 0.0 { self_temp } else { sharer_temp }
			}).sum::<f32>();

			if (partial_heat_capacities.iter().fold(0.0, |acc, partial_heat_capacity| acc - partial_heat_capacity.min(0.0)) / sharer.heat_capacity()) < 0.1 {
				exchange_energy += self.temperature_share(sharer, 0.4);
			}
		}

		return_tile.thermal_energy.store(exchange_energy, Relaxed);
		
		return_tile
	}

	/// positive means us to them
	pub(crate) fn temperature_share(&self, sharer: &Tile, coeff: f32) -> f32 {
		let delta = self.get_temperature() - sharer.get_temperature();
		let mut heat = 0.0;
		if delta.abs() > MINIMUM_TEMPERATURE_DELTA_TO_CONSIDER {
			let our = self.heat_capacity();
			let their = sharer.heat_capacity();
			if our > MINIMUM_HEAT_CAPACITY && their > MINIMUM_HEAT_CAPACITY {
				heat = (coeff * delta * our * their) / (our + their);
			}
		}
		heat
	}

	pub(crate) fn react(&self) {
		if self.get_temperature() > 900.0 && self.gas.get_gas(GAS_TOXINS) > ATMOS_EPSILON && self.gas.get_gas(GAS_CARBON_DIOXIDE) > ATMOS_EPSILON {
			if self.gas.get_gas(GAS_AGENT_B) > ATMOS_EPSILON {
				let reaction_rate = (self.gas.get_gas(GAS_CARBON_DIOXIDE)*0.75)
					.min((self.gas.get_gas(GAS_TOXINS)*0.25)
					.min(self.gas.get_gas(GAS_AGENT_B)*0.05));
				if reaction_rate > ATMOS_EPSILON {
					self.gas.adjust_gas(GAS_CARBON_DIOXIDE, -reaction_rate);
					self.gas.adjust_gas(GAS_OXYGEN, reaction_rate);
					self.gas.adjust_gas(GAS_AGENT_B, -reaction_rate*0.05);
					self.change_thermal_energy(20000.0 * reaction_rate);
				}
			}

			if self.gas.get_gas(GAS_FARTS) > ATMOS_EPSILON {
				let reaction_rate = (self.gas.get_gas(GAS_CARBON_DIOXIDE)*0.75)
					.min((self.gas.get_gas(GAS_TOXINS)*0.25)
					.min(self.gas.get_gas(GAS_FARTS)*0.05));
				if reaction_rate > ATMOS_EPSILON {
					self.gas.adjust_gas(GAS_CARBON_DIOXIDE, -reaction_rate);
					self.gas.adjust_gas(GAS_TOXINS, reaction_rate);
					self.gas.adjust_gas(GAS_FARTS, -reaction_rate*0.05);
					self.change_thermal_energy(10000.0 * reaction_rate);
				}
			}
		}

		if self.gas.get_gas(GAS_TOXINS) > ATMOS_EPSILON && self.get_temperature() > FIRE_MINIMUM_TEMPERATURE_TO_EXIST {
			let temperature_scale = if self.get_temperature() > PLASMA_UPPER_TEMPERATURE{
				1.0 
			} else { 
				(self.get_temperature() - PLASMA_MINIMUM_BURN_TEMPERATURE) / (PLASMA_UPPER_TEMPERATURE - PLASMA_MINIMUM_BURN_TEMPERATURE)
			};
			let oxygen_burn_rate = 1.4 - temperature_scale;
			let plasma_burn_rate = if self.gas.get_gas(GAS_OXYGEN) > self.gas.get_gas(GAS_TOXINS) * PLASMA_OXYGEN_FULLBURN {
				self.gas.get_gas(GAS_TOXINS) * temperature_scale / 4.0
			} else {
				(self.gas.get_gas(GAS_OXYGEN) / PLASMA_OXYGEN_FULLBURN) * temperature_scale / 4.0
			};

			if plasma_burn_rate > ATMOS_EPSILON {
				self.gas.adjust_gas(GAS_TOXINS, -plasma_burn_rate / 3.0);
				self.gas.adjust_gas(GAS_OXYGEN, -plasma_burn_rate * oxygen_burn_rate);
				self.gas.adjust_gas(GAS_CARBON_DIOXIDE, plasma_burn_rate / 3.0);
				self.change_thermal_energy(FIRE_PLASMA_ENERGY_RELEASED * plasma_burn_rate);
			}

		}

	}

	pub(crate) fn apply(&self, adder: &GasMixtureDelta) {
		if self.status == TileStatus::Sealed || self.status == TileStatus::Immutable {
			return;
		}
		self.change_thermal_energy(adder.thermal_energy.load(Relaxed));

		(0..GAS_COUNT).for_each(|i| {
			self.gas.adjust_gas(i, adder.gases[i].load(Relaxed));
		});
	}
}

/////////////////////////////////////////////////////////////////////////////////


pub(crate) struct Zlevel {
	tiles: Grid<Tile>,
	paused: bool,
}

impl Zlevel {
	pub(crate) fn new(maxx: usize, maxy: usize) -> Self {
		Self {
			tiles: Grid::new(maxx, maxy),
			paused: false,
		}
	}

	pub(crate) fn set_size(&mut self, maxx: usize, maxy: usize) {
		if maxx > self.tiles.cols() {
			let diff = maxx - self.tiles.cols();
			self.tiles.expand_cols(diff)
		} else if maxx < self.tiles.cols() {
			let diff = self.tiles.cols() - maxx;
			(0..diff).for_each(|_| {self.tiles.delete_col(self.tiles.cols()-1); });
		}

		if maxy > self.tiles.rows() {
			let diff = maxx - self.tiles.rows();
			self.tiles.expand_rows(diff)
		} else if maxy < self.tiles.rows() {
			let diff = self.tiles.rows() - maxx;
			(0..diff).for_each(|_| {self.tiles.delete_col(self.tiles.cols()-1); });
		}
	}

	pub(crate) fn try_get_coords(&self, x: usize, y: usize) -> Option<&Tile> {
		self.tiles.get(x, y)
	}

	pub(crate) fn get_mut_coords(&mut self, x: usize, y: usize) -> &mut Tile {
		self.tiles.get_mut(x, y).expect("Tile doesn't exist!")
	}

	pub(crate) fn process_flow(&self) {
		let deltas: Grid<GasMixtureDelta> = Grid::new(self.tiles.rows(), self.tiles.cols());

		self.tiles.flatten()
		.par_iter()
		.enumerate()
		.map(|(idx, tile)| { (idx / self.tiles.cols(), idx % self.tiles.cols(), tile) })
		.filter(|(row, col, _)| {
			(row + col) % 2 == 0
		}).for_each(|(row, col, tile)| {
			if tile.status != TileStatus::Sealed {
				let up = self.try_get_coords(row, col+1);
				if let Some(neighbor) = up && 
				neighbor.status != TileStatus::Sealed {
					let delta = tile.share(neighbor, 0.2, 0.2);
					deltas[(row,col)].subtract(&delta);
					deltas[(row,col+1)].add(&delta);
				}
				
				let right = self.try_get_coords(row+1, col);
				if let Some(neighbor) = right && 
				neighbor.status != TileStatus::Sealed {
					let delta = tile.share(neighbor, 0.2, 0.2);
					deltas[(row,col)].subtract(&delta);
					deltas[(row+1,col)].add(&delta);
				}
			}
		});

		self.tiles.flatten()
		.par_iter()
		.enumerate()
		.map(|(idx, tile)| { (idx / self.tiles.cols(), idx % self.tiles.cols(), tile) })
		.filter(|(row, col, _)| {
			(row + col) % 2 == 1
		}).for_each(|(row, col, tile)| {
			if tile.status != TileStatus::Sealed {
				let up = self.try_get_coords(row, col+1);
				if let Some(neighbor) = up && 
				neighbor.status != TileStatus::Sealed {
					let delta = tile.share(neighbor, 0.2, 0.2);
					deltas[(row,col)].subtract(&delta);
					deltas[(row,col+1)].add(&delta);
				}
				
				let right = self.try_get_coords(row+1, col);
				if let Some(neighbor) = right && 
				neighbor.status != TileStatus::Sealed {
					let delta = tile.share(neighbor, 0.2, 0.2);
					deltas[(row,col)].subtract(&delta);
					deltas[(row+1,col)].add(&delta);
				}
			}
		});

		self.tiles.flatten().par_iter().zip(deltas.flatten()).for_each(|(grid, delta)| {
			grid.apply(delta);
		});
	}

	fn process_reactions(&self) {
		self.tiles.flatten().par_iter().for_each(|tile| tile.react());
	}

	pub(crate) fn tick(&self) {
		if self.paused {
			return;
		}
			self.process_flow();
			self.process_reactions();
		}
}


/// make sure your on the main thread using this bud
pub(crate) static GOONMOS: Mutex<World> = Mutex::new(World::new());

pub(crate) struct World {
	zlevels: Mutex<Vec<Zlevel>>,
	maxx: AtomicUsize,
	maxy: AtomicUsize,
}

impl World {
	pub(crate) const fn new() -> Self {
		World { zlevels: Mutex::new(Vec::new()), maxx: AtomicUsize::new(0), maxy: AtomicUsize::new(0)}
	}

	pub(crate) fn set_zlevels(&self, new_z: usize) {
		let mut lock = self.zlevels.lock().unwrap();
		if new_z == lock.len() { return }
		if new_z > lock.len() {
			(0..(new_z-lock.len()))
			.for_each(|_| { 
				lock.push(Zlevel::new(self.maxx.load(Relaxed), self.maxy.load(Relaxed)));
			});
		} else {
			self.zlevels.lock().unwrap().truncate(new_z);
		}   
	}

	pub(crate) fn set_size(&self, maxx: usize, maxy: usize) {
		self.maxx.store(maxx, Relaxed);
		self.maxy.store(maxy, Relaxed);
		self.zlevels.lock().unwrap().iter_mut().for_each(|x| x.set_size(maxx, maxy));
	}

	pub(crate) fn initialize_zlevel_to_map(&self, z: usize) {
		let lock = &mut self.zlevels.lock().unwrap()[z];
		let z = z + 1;
		let map_zlevel = block(
			ByondXYZ::from((1, 1, z as u16)),
			ByondXYZ::from((self.maxx.load(Relaxed) as u16, self.maxy.load(Relaxed) as u16, z as u16))).expect("Can't find that block!");
		map_zlevel.iter().for_each(|turf| {
			let coords = turf.xyz().unwrap();
			let tile = lock.get_mut_coords(coords.x() as usize - 1, coords.y() as usize - 1);
			GASES_NAMES.iter().enumerate().for_each(|(gas_idx, name)| {
				tile.gas.set_gas(gas_idx, turf.read_var(name).unwrap_or_else(|_| 
					panic!("Missing gas: {}. If you are changing gases, make sure both rust and byond match!", name)));
			});
			tile.heat_capacity.store(turf.read_var("heat_capacity").expect("No heat_capacity var"), Relaxed);
			tile.set_temperature(turf.read_var("temperature").expect("No temperature var"));
			tile.status = match turf.read_var::<_, usize>("state").expect("fuck") {
				1 => TileStatus::Sealed,
				2 => TileStatus::Immutable,
				_ => TileStatus::Normal,
			}
			
		});
	}

	pub(crate) fn get_gas_at_coords(&self, index: usize, x: usize, y: usize, z: usize) -> f32 {
		self.zlevels.lock().unwrap()[z].tiles.get(x, y).expect("Tile doesn't exist!").gas.get_gas(index)
	}

	pub(crate) fn set_gas_at_coords(&self, value: f32, index: usize, x: usize, y: usize, z: usize) {
		self.zlevels.lock().unwrap()[z].tiles.get(x, y).expect("Tile doesn't exist!").gas.set_gas(index, value);
	}

	pub(crate) fn adjust_gas_at_coords(&self, value: f32, index: usize, x: usize, y: usize, z: usize) {
		self.zlevels.lock().unwrap()[z].tiles.get(x, y).expect("Tile doesn't exist!").gas.adjust_gas(index, value);
	}

	pub(crate) fn clone_tile_at_coords(&self, x: usize, y: usize, z: usize) -> Tile {
		self.zlevels.lock().unwrap()[z].tiles.get(x, y).expect("Tile doesn't exist!").clone()
	}

	pub(crate) fn get_pressure_at_coords(&self, x: usize, y: usize, z: usize) -> f32 {
		self.zlevels.lock().unwrap()[z].tiles.get(x, y).expect("Tile doesn't exist!").pressure()
	}

	pub(crate) fn get_temperature_at_coords(&self, x: usize, y: usize, z: usize) -> f32 {
		self.zlevels.lock().unwrap()[z].tiles.get(x, y).expect("Tile doesn't exist!").get_temperature()
	}

	pub(crate) fn set_temperature_at_coords(&self, value: f32, x: usize, y: usize, z: usize) {
		self.zlevels.lock().unwrap()[z].tiles.get(x, y).expect("Tile doesn't exist!").set_temperature(value);
	}

	pub(crate) fn adjust_temperature_at_coords(&self, value: f32, x: usize, y: usize, z: usize) {
		self.zlevels.lock().unwrap()[z].tiles.get(x, y).expect("Tile doesn't exist!").set_temperature(value);
	}

	pub(crate) fn get_thermal_energy_at_coords(&self, x: usize, y: usize, z: usize) -> f32 {
		self.zlevels.lock().unwrap()[z].tiles.get(x, y).expect("Tile doesn't exist!").get_thermal_energy()
	}

	pub(crate) fn process_world(&self) {
		self.zlevels.lock().unwrap().iter().for_each(|x| x.tick());
	}
}
