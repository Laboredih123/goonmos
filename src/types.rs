use grid::Grid;
use meowtonin::{ByondXYZ};
use meowtonin::misc::{block};
use rayon::prelude::*;
use std::sync::{Mutex, RwLock};

use crate::defines::*;

// my greatest sin.
// ok so you might wonder, why do we have this?
// well all our functions never cause threads to touch the same tiles at once
// but rust doesnt know that
// we cant just use the raw type, cause rust doesnt allow multiple mutable references
// atomics work, but they ruin optimisations cause llvm doesnt like messing with em
// cells dont work, because theyre single threaded only
// so this type holds a cell that we tell rust ong bro this is send and sync
// this is technically severely ungodly UB but im too cool and know all my code
// if you EVER break the assumption that no tiles overlap woe upon you data race.

#[derive(Eq, PartialEq, Debug, Clone, Default)]
pub(crate) struct TrustMe<T: Copy> (std::cell::Cell<T>);

impl<T: Copy> TrustMe<T> {
	#[inline(always)]
	pub(crate) const fn new(val: T) -> Self {
		Self(std::cell::Cell::new(val))
	}

	#[inline(always)]
	pub(crate) fn get(&self) -> T {
		self.0.get()
	}

	#[inline(always)]
	pub(crate) fn replace(&self, value: T) {
		self.0.set(value);
	}
}

impl<T: Copy> From<T> for TrustMe<T> {
	fn from(value: T) -> Self {
		TrustMe(value.into())
	}
}

// we never let the tiles overlap, so lets appease rust
unsafe impl<T: Copy> Send for TrustMe<T> {}
unsafe impl<T: Copy> Sync for TrustMe<T> {}


#[derive(Default, Debug)]
#[repr(align(64))]
pub(crate) struct GasMixtureDelta {
	pub(crate) gases: [TrustMe<f32>; GAS_COUNT],
	pub(crate) thermal_energy: TrustMe<f32>,
}

impl GasMixtureDelta {
	pub(crate) fn new(gases: [f32; GAS_COUNT], thermal_energy: f32) -> Self {
		GasMixtureDelta {
			gases: unsafe { std::mem::transmute::<[f32; GAS_COUNT], [TrustMe<f32>; GAS_COUNT]>(gases) },
			thermal_energy: thermal_energy.into(),
		}
	}
	
	#[inline]
	pub(crate) fn add(&self, adder: &GasMixtureDelta) {
		(0..GAS_COUNT).for_each(|i| {
			self.gases[i].replace(self.gases[i].get() + adder.gases[i].get());
		});

		self.thermal_energy.replace(self.thermal_energy.get() + adder.thermal_energy.get());
	}
	
	#[inline]
	pub(crate) fn subtract(&self, adder: &GasMixtureDelta) {
		(0..GAS_COUNT).for_each(|i| {
			self.gases[i].replace(self.gases[i].get() - adder.gases[i].get());
		});

		self.thermal_energy.replace(self.thermal_energy.get() - adder.thermal_energy.get());
	}
}

#[derive(Default, Debug, Clone)]
#[repr(align(64))]
pub(crate) struct GasMixture {
	gases: [TrustMe<f32>; GAS_COUNT],
	heat_capacity: TrustMe<f32>,
	moles: TrustMe<f32>,
	recalculate: TrustMe<bool>,
}

impl GasMixture {
	#[inline]
	pub(crate) fn get_gas(&self, index: usize) -> f32 {
		self.gases[index].get()
	}
	
	#[inline]
	pub(crate) fn set_gas(&self, index: usize, value: f32) {
		self.recalculate.replace(true);
		self.gases[index].replace(value);
	}

	#[inline]
	pub(crate) fn adjust_gas(&self, index: usize, value: f32) {
		let current = self.get_gas(index);
		let value = current + value;
		self.set_gas(index, value);
	}
	
	pub(crate) fn refresh_cache(&self) {
		let mut moles_sum = 0.0;
		let mut heat_capacity_sum = 0.0;
		(0..GAS_COUNT).for_each(|idx| {
			moles_sum += self.get_gas(idx);
			heat_capacity_sum += self.get_gas(idx) * SPECIFIC_HEATS[idx];
		});
		self.moles.replace(moles_sum);
		self.heat_capacity.replace(heat_capacity_sum);
		self.recalculate.replace(false);
	}

	#[inline]
	pub(crate) fn moles(&self) -> f32 {
		if self.recalculate.get() {
			self.refresh_cache();
		}
		self.moles.get()
	}

	#[inline]
	pub(crate) fn heat_capacity(&self) -> f32 {
		if self.recalculate.get() {
			self.refresh_cache();
		}
		self.heat_capacity.get()
	}

	#[inline]
	pub(crate) fn zero_out(&self) {
		self.gases.iter().for_each(|item| { item.replace(0.0); });
		self.recalculate.replace(true);
	}
}


impl From<[TrustMe<f32>; GAS_COUNT]> for GasMixture {
	fn from(value: [TrustMe<f32>; GAS_COUNT]) -> Self {
		GasMixture {
			gases: value, //same sizes
			heat_capacity: 0.0.into(),
			moles: 0.0.into(),
			recalculate: true.into()
		}
	}
}


/////////////////////////////////////////////////////////////////////////////////


#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum TileStatus {
	/// Open tile
	Normal,
	/// Constantly shares with an environment
	Exposed(usize),
	/// Does not change, is able to transfer to others
	Immutable,
	/// Pure obstacle, shares NOTHIN
	Sealed,
}

#[derive(Debug, Clone)]
#[repr(align(64))]
pub(crate) struct Tile {
	pub(crate) gas: GasMixture,
	pub(crate) status: TrustMe<TileStatus>,
	pub(crate) heat_capacity: TrustMe<f32>,
	pub(crate) thermal_energy: TrustMe<f32>,
	pub(crate) wall: TrustMe<bool>,
	pub(crate) sharing_coefficent: TrustMe<f32>,
	superconducting: TrustMe<bool>,
}

impl Default for Tile {
	fn default() -> Self {
		Tile {
			gas: GasMixture::default(),
			status: TileStatus::Normal.into(),
			heat_capacity: 20000.0.into(),
			thermal_energy: 0.0.into(),
			wall: false.into(),
			sharing_coefficent: 0.2.into(),
			superconducting: false.into(),
		}
	}
}


impl Tile {
	pub(crate) fn heat_capacity(&self) -> f32 {
		self.heat_capacity.get() + self.gas.heat_capacity()
	}

	
	pub(crate) fn get_thermal_energy(&self) -> f32 {
		self.thermal_energy.get()
	}

	
	pub(crate) fn change_thermal_energy(&self, value: f32) {
		let new_value = self.get_thermal_energy() + value;
		if !new_value.is_finite() { return; }
		self.thermal_energy.replace(new_value);
	}

	
	pub(crate) fn get_temperature(&self) -> f32 {
		self.get_thermal_energy() / self.heat_capacity()
	}

	
	pub(crate) fn set_temperature(&self, value: f32) {
		let new_value = value * self.heat_capacity();
		if !new_value.is_finite() { return; }
		self.thermal_energy.replace(new_value);
	}

	
	pub(crate) fn pressure(&self) -> f32 {
		(self.gas.moles() * IDEAL_GAS_CONSTANT * self.get_temperature()) / CELL_VOLUME
	}

	
	pub(crate) fn share(&self, sharer: &Tile, our_coeff: f32, sharer_coeff: f32) -> Option<GasMixtureDelta> {
		if sharer.wall.get() || sharer.status.get() == TileStatus::Sealed || (
			sharer.status.get() == TileStatus::Immutable && self.status.get() == TileStatus::Immutable) {
				return None
			}

		let deltas: [f32; GAS_COUNT] = core::array::from_fn(|idx| {
			let delta = self.gas.get_gas(idx) - sharer.gas.get_gas(idx);
			let scaled_delta = if delta > 0.0 { delta * our_coeff } else { delta * sharer_coeff };
			if scaled_delta.abs() > ATMOS_EPSILON { scaled_delta } else { 0.0 }
		});
		
		let mut exchange_energy = 0.0;
		if (self.get_temperature() - sharer.get_temperature()).abs() > MINIMUM_TEMPERATURE_DELTA_TO_CONSIDER {
			let self_temp = self.get_temperature();
			let sharer_temp = sharer.get_temperature();
			let partial_heat_capacities: [f32; GAS_COUNT] = core::array::from_fn(|idx| {
				deltas[idx] * SPECIFIC_HEATS[idx]
			});

			exchange_energy += partial_heat_capacities.iter().map(|heat_capacity| {
				heat_capacity * if *heat_capacity > 0.0 { self_temp } else { sharer_temp }
			}).sum::<f32>();

			if (partial_heat_capacities.iter().fold(0.0, |acc, partial_heat_capacity| acc - partial_heat_capacity.min(0.0)) / sharer.heat_capacity()) < 0.1 {
				exchange_energy += self.temperature_share(sharer, 0.4);
			}
		}

		Some(GasMixtureDelta::new(deltas, exchange_energy))
	}

	/// positive means us to them
	
	pub(crate) fn temperature_share(&self, sharer: &Tile, coeff: f32) -> f32 {
		self.temperature_expose(sharer.get_temperature(), sharer.heat_capacity(), coeff)
	}

	
	pub(crate) fn temperature_expose(&self, sharer_temperature: f32, sharer_heat_capacity: f32, coeff: f32) -> f32 {
		let delta = self.get_temperature() - sharer_temperature;
		let mut heat = 0.0;
		if delta.abs() > MINIMUM_TEMPERATURE_DELTA_TO_CONSIDER {
			let our = self.heat_capacity();
			if our > MINIMUM_HEAT_CAPACITY && sharer_heat_capacity > MINIMUM_HEAT_CAPACITY {
				heat = (coeff * delta * our * sharer_heat_capacity) / (our + sharer_heat_capacity);
			}
		}
		heat
	}

	
	pub(crate) fn react(&self) {
		if matches!(self.status.get(), TileStatus::Immutable | TileStatus::Sealed) {
			return;
		}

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

	
	pub(crate) fn check_superconduction(&self, starting: bool) {
		match self.status.get() {
			TileStatus::Immutable => return,
			TileStatus::Sealed => return,
			_ => (),
		}

		self.superconducting.replace(self.get_temperature() > if starting { MINIMUM_TEMPERATURE_START_SUPERCONDUCTION } else { MINIMUM_TEMPERATURE_FOR_SUPERCONDUCTION });
	}

	pub(crate) fn apply(&self, adder: &GasMixtureDelta) {
		match self.status.get() {
			TileStatus::Sealed => return,
			TileStatus::Immutable => return,
			_ => (),
		}
		self.change_thermal_energy(adder.thermal_energy.get());

		(0..GAS_COUNT).for_each(|i| {
			self.gas.adjust_gas(i, adder.gases[i].get());
		});
	}

	pub(crate) fn remove_ratio(&self, ratio: f32) -> GasMixtureDelta {
		let ratio = ratio.clamp(0.0, 1.0);
		if ratio == 0.0 { return GasMixtureDelta::default(); }
		let mut deltas: [f32; GAS_COUNT] = [0.0; GAS_COUNT];
		let mut thermal_energy = 0.0;
		let temperature = self.get_temperature();
		SPECIFIC_HEATS.iter().enumerate().for_each(|(idx, specific_heat)| {
			let delta = self.gas.get_gas(idx) * ratio;
			deltas[idx] = delta;
			thermal_energy += delta * specific_heat * temperature;
			self.gas.adjust_gas(idx, -delta);
		});
		self.change_thermal_energy(-thermal_energy);

		GasMixtureDelta::new(deltas, thermal_energy)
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

	pub(crate) fn precalculate_wall_sides(&self) {
		self.tiles.flatten()
		.par_iter()
		.enumerate()
		.map(|(idx, tile)| { (idx / self.tiles.cols(), idx % self.tiles.cols(), tile) })
		.for_each(|(row, col, tile)| {
			let mut count = 1.0;
			if let TileStatus::Exposed(_) = tile.status.get() { count += 1.0}
			if self.try_get_coords(row, col+1).is_some_and(|neighbor| !neighbor.wall.get()) { count += 1.0; }
			if self.try_get_coords(row+1, col).is_some_and(|neighbor| !neighbor.wall.get()) { count += 1.0; }
			if col > 0 && self.try_get_coords(row, col-1).is_some_and(|neighbor| !neighbor.wall.get()) { count += 1.0; }
			if row > 0 && self.try_get_coords(row-1, col).is_some_and(|neighbor| !neighbor.wall.get()) { count += 1.0; }

			tile.sharing_coefficent.replace(1.0 / count);
		});
	}

	pub(crate) fn set_wall(&self, row: usize, col: usize, wall: bool) {
		let tile = self.try_get_coords(row, col).unwrap();
		if tile.wall.get() == wall {
			return;
		}
		tile.wall.replace(wall);
		let change = if wall { -1.0 } else { 1.0 };

		let update_sharer = |neighbor: &Tile| {
			let old = (1.0 / neighbor.sharing_coefficent.get()).round();
			neighbor.sharing_coefficent.replace(1.0 / (old + change));
			Some(())
		};

		self.try_get_coords(row, col+1).and_then(update_sharer);
		self.try_get_coords(row+1, col).and_then(update_sharer);
		if col > 0 {
			self.try_get_coords(row, col-1).and_then(update_sharer);
		}
		if row > 0 {
			self.try_get_coords(row-1, col).and_then(update_sharer);
		}

		if wall { tile.gas.zero_out(); }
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
			if !(tile.wall.get() || tile.status.get() == TileStatus::Sealed) {
				let our_coeff = tile.sharing_coefficent.get();

				if let TileStatus::Exposed(idx) = tile.status.get()
					&& let Some(environment) = GOONMOS.read().unwrap().try_get_environment(idx) 
						&& let Some(delta) = tile.share(&environment, our_coeff, 0.5) {
							deltas[(row, col)].subtract(&delta);
				}

				let up = self.try_get_coords(row, col+1);
				if let Some(neighbor) = up
					&& let Some(delta) = tile.share(neighbor, our_coeff, neighbor.sharing_coefficent.get()) {
						deltas[(row,col)].subtract(&delta);
						deltas[(row,col+1)].add(&delta);
				}
				
				let right = self.try_get_coords(row+1, col);
				if let Some(neighbor) = right
					&& let Some(delta) = tile.share(neighbor, our_coeff, neighbor.sharing_coefficent.get()) {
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
			if !(tile.wall.get() || tile.status.get() == TileStatus::Sealed) {
				let our_coeff = tile.sharing_coefficent.get();

				if let TileStatus::Exposed(idx) = tile.status.get()
					&& let Some(environment) = GOONMOS.read().unwrap().try_get_environment(idx)
						&& let Some(delta) = tile.share(&environment, our_coeff, 0.5) {
							deltas[(row, col)].subtract(&delta);
				}

				let up = self.try_get_coords(row, col+1);
				if let Some(neighbor) = up
					&& let Some(delta) = tile.share(neighbor, our_coeff, neighbor.sharing_coefficent.get()) {
						deltas[(row,col)].subtract(&delta);
						deltas[(row,col+1)].add(&delta);
				}
				
				let right = self.try_get_coords(row+1, col);
				if let Some(neighbor) = right
					&& let Some(delta) = tile.share(neighbor, our_coeff, neighbor.sharing_coefficent.get()) {
						deltas[(row,col)].subtract(&delta);
						deltas[(row+1,col)].add(&delta);
				}
			}
		});

		self.tiles.flatten().par_iter().zip(deltas.flatten()).for_each(|(grid, delta)| {
			grid.apply(delta);
			grid.check_superconduction(true);
		});
	}

	fn process_reactions(&self) {
		self.tiles.flatten().par_iter().for_each(|tile| tile.react());
	}

	fn process_superconduction(&self) {
		let deltas: Grid<TrustMe<f32>> = Grid::new(self.tiles.rows(), self.tiles.cols());

			self.tiles.flatten()
			.par_iter()
			.enumerate()
			.map(|(idx, tile)| { (idx / self.tiles.cols(), idx % self.tiles.cols(), tile) })
			.filter(|(row, col, _)| {
			(row + col) % 2 == 0
			}).for_each(|(row, col, tile)| {
				if tile.superconducting.get() {
					let wall = tile.wall.get();
					let mut our_heat_delta = deltas[(row,col)].get();

					if let TileStatus::Exposed(idx) = tile.status.get()
						&& let Some(environment) = GOONMOS.read().unwrap().try_get_environment(idx)
						&& (wall || environment.wall.get()) {
							our_heat_delta -= tile.temperature_share(&environment, 0.18);
						}

					let up = self.try_get_coords(row, col+1);
					if let Some(neighbor) = up && (wall || neighbor.wall.get()) && 
					neighbor.status.get() != TileStatus::Sealed {
						let delta = tile.temperature_share(neighbor, 0.18);
						our_heat_delta -= delta;
						deltas[(row,col+1)].replace(deltas[(row,col+1)].get() + delta);
						neighbor.check_superconduction(false);
					}
					
					let right = self.try_get_coords(row+1, col);
					if let Some(neighbor) = right && (wall || neighbor.wall.get()) && 
					neighbor.status.get() != TileStatus::Sealed {
						let delta = tile.temperature_share(neighbor, 0.18);
						our_heat_delta -= delta;
						deltas[(row+1,col)].replace(deltas[(row+1,col)].get() + delta);
						neighbor.check_superconduction(false);
					}

					if col > 0 {
						let down = self.try_get_coords(row, col-1);
						if let Some(neighbor) = down && (wall || neighbor.wall.get()) &&
						neighbor.status.get() != TileStatus::Sealed {
							let delta = tile.temperature_share(neighbor, 0.18);
							our_heat_delta -= delta;
							deltas[(row,col-1)].replace(deltas[(row,col-1)].get() + delta);
							neighbor.check_superconduction(false);
						}
					}
					
					if row > 0 {
						let left = self.try_get_coords(row-1, col);
						if let Some(neighbor) = left && (wall || neighbor.wall.get()) && 
						neighbor.status.get() != TileStatus::Sealed {
							let delta = tile.temperature_share(neighbor, 0.18);
							our_heat_delta -= delta;
							deltas[(row-1,col)].replace(deltas[(row-1,col)].get() + delta);
							neighbor.check_superconduction(false);
						}
					}

					our_heat_delta -= tile.temperature_expose(2.7, 7000.0, 0.15);

					deltas[(row,col)].replace(our_heat_delta);
				}
			});

		self.tiles.flatten()
		.par_iter()
		.enumerate()
		.map(|(idx, tile)| { (idx / self.tiles.cols(), idx % self.tiles.cols(), tile) })
		.filter(|(row, col, _)| {
			(row + col) % 2 == 1
		}).for_each(|(row, col, tile)| {
			if tile.superconducting.get() {
				let wall = tile.wall.get();
				let mut our_heat_delta = deltas[(row,col)].get();

				if let TileStatus::Exposed(idx) = tile.status.get()
					&& let Some(environment) = GOONMOS.read().unwrap().try_get_environment(idx)
					&& (wall || environment.wall.get()) {
						our_heat_delta -= tile.temperature_share(&environment, 0.18);
					}

				let up = self.try_get_coords(row, col+1);
				if let Some(neighbor) = up && (wall || neighbor.wall.get()) && 
				neighbor.status.get() != TileStatus::Sealed {
					let delta = tile.temperature_share(neighbor, 0.18);
					our_heat_delta -= delta;
					deltas[(row,col+1)].replace(deltas[(row,col+1)].get() + delta);
					neighbor.check_superconduction(false);
				}
				
				let right = self.try_get_coords(row+1, col);
				if let Some(neighbor) = right && (wall || neighbor.wall.get()) && 
				neighbor.status.get() != TileStatus::Sealed {
					let delta = tile.temperature_share(neighbor, 0.18);
					our_heat_delta -= delta;
					deltas[(row+1,col)].replace(deltas[(row+1,col)].get() + delta);
					neighbor.check_superconduction(false);
				}

				if col > 0 {
					let down = self.try_get_coords(row, col-1);
					if let Some(neighbor) = down && (wall || neighbor.wall.get()) &&
					neighbor.status.get() != TileStatus::Sealed {
						let delta = tile.temperature_share(neighbor, 0.18);
						our_heat_delta -= delta;
						deltas[(row,col-1)].replace(deltas[(row,col-1)].get() + delta);
						neighbor.check_superconduction(false);
					}
				}
				
				if row > 0 {
					let left = self.try_get_coords(row-1, col);
					if let Some(neighbor) = left && (wall || neighbor.wall.get()) && 
					neighbor.status.get() != TileStatus::Sealed {
						let delta = tile.temperature_share(neighbor, 0.18);
						our_heat_delta -= delta;
						deltas[(row-1,col)].replace(deltas[(row-1,col)].get() + delta);
						neighbor.check_superconduction(false);
					}
				}

				our_heat_delta -= tile.temperature_expose(2.7, 7000.0, 0.15);

				deltas[(row,col)].replace(our_heat_delta);
			}
		});

		self.tiles.flatten().par_iter().zip(deltas.flatten()).for_each(|(grid, delta)| {
			match grid.status.get() {
				TileStatus::Immutable => (),
				TileStatus::Sealed => (),
				_ => {
					grid.change_thermal_energy(delta.get());
					grid.check_superconduction(false);
				},
			}
		});
	}

	pub(crate) fn tick(&self) {
		if self.paused {
			return;
		}
			self.process_reactions();
			self.process_flow();
			self.process_superconduction();
		}
}


/// make sure your on the main thread using this bud
pub(crate) static GOONMOS: RwLock<World> = RwLock::new(World::new());

pub(crate) struct World {
	zlevels: Mutex<Vec<Zlevel>>,
	maxx: TrustMe<usize>,
	maxy: TrustMe<usize>,
	pub(crate) environments: RwLock<Vec<Tile>>,
}

impl World {
	pub(crate) const fn new() -> Self {
		World { zlevels: Mutex::new(Vec::new()), maxx: TrustMe::new(0), maxy: TrustMe::new(0), environments: RwLock::new(Vec::new())}
	}

	pub(crate) fn set_zlevels(&self, new_z: usize) {
		let mut lock = self.zlevels.lock().unwrap();
		if new_z == lock.len() { return }
		if new_z > lock.len() {
			(0..(new_z-lock.len()))
			.for_each(|_| { 
				lock.push(Zlevel::new(self.maxx.get(), self.maxy.get()));
			});
		} else {
			self.zlevels.lock().unwrap().truncate(new_z);
		}   
	}

	pub(crate) fn set_size(&self, maxx: usize, maxy: usize) {
		self.maxx.replace(maxx);
		self.maxy.replace(maxy);
		self.zlevels.lock().unwrap().iter_mut().for_each(|x| x.set_size(maxx, maxy));
	}

	pub(crate) fn initialize_all_zlevels_to_map(&self) {
		let zlevels = self.zlevels.lock().unwrap().len();
		(0..zlevels).for_each(|i| self.initialize_zlevel_to_map(i));
	}

	pub(crate) fn initialize_zlevel_to_map(&self, z: usize) {
		let lock = &self.zlevels.lock().unwrap()[z];
		let z = z + 1;
		block(
	ByondXYZ::from((1, 1, z as u16)),
	ByondXYZ::from((self.maxx.get() as u16, self.maxy.get() as u16, z as u16)))
		.expect("Can't find that block!")
		.iter()
		.map(|turf| {
			let coords = turf.xyz().unwrap();
			let default: Vec<f32> = turf.call("goonmos_init", [()]).unwrap();
			let gas: [f32; GAS_COUNT] = core::array::from_fn(|idx| {
				default[idx]
			});
			let other: [f32; 5] = core::array::from_fn(|idx| {
				default[GAS_COUNT+idx]
			});
			((coords.x() as usize - 1, coords.y() as usize - 1), gas, other)
		})
		.collect::<Vec<((usize, usize), [f32; GAS_COUNT], [f32; 5])>>()
		.par_iter()
		.for_each(|((x, y), gases, other)| {
			let tile = lock.try_get_coords(*x, *y).unwrap();
			(0..GAS_COUNT).for_each(|gas_idx| {
				tile.gas.set_gas(gas_idx, gases[gas_idx]);
			});
			
			tile.heat_capacity.replace(other[0]);
			tile.set_temperature(other[1]);
			tile.status.replace(match other[2] as usize {
				0 => TileStatus::Normal,
				1 => TileStatus::Sealed,
				2 => TileStatus::Immutable,
				3 => TileStatus::Exposed(other[3] as usize),
				_ => panic!("dumb fuck!"),
			});
			tile.wall.replace(other[4] != 0.0);
		});

		lock.precalculate_wall_sides();
	}

	pub(crate) fn try_get_environment(&self, idx: usize) -> Option<Tile> {
		self.environments.read().unwrap().get(idx).cloned()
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

	pub(crate) fn set_wall_at_coords(&self, x: usize, y: usize, z: usize, wall: bool) {
		self.zlevels.lock().unwrap()[z].set_wall(x, y, wall);
	}

	pub(crate) fn process_world(&self) {
		self.zlevels.lock().unwrap().iter().for_each(|x| x.tick());
	}
}
