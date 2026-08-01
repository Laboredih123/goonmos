use grid::Grid;
use rayon::prelude::*;
use crate::defines::MINIMUM_TEMPERATURE_FOR_SUPERCONDUCTION;
use crate::defines::T_0C;
use crate::types::*;
use crate::world::*;


pub(crate) struct Zlevel {
	pub(crate) tiles: Grid<Tile>,
	pub(crate) paused: bool,
}

impl Zlevel {
	pub(crate) fn new(maxx: usize, maxy: usize) -> Self {
		Self {
			tiles: Grid::new(maxx as usize, maxy as usize),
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

	pub(crate) fn precalculate_values(&self) {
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
					&& let Some(environment) = GOONMOS.read().unwrap().try_get_environment(idx as usize) 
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
					&& let Some(environment) = GOONMOS.read().unwrap().try_get_environment(idx as usize) 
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
					let our_coefficient = tile.conduction_coefficient.get() as f32;

					let up = self.try_get_coords(row, col+1);
					if let Some(neighbor) = up && (wall || neighbor.wall.get()) && 
					neighbor.status.get() != TileStatus::Sealed {
						let delta = tile.temperature_share(neighbor, 0.1*(our_coefficient+neighbor.conduction_coefficient.get() as f32)/12.0);
						our_heat_delta -= delta;
						deltas[(row,col+1)].replace(deltas[(row,col+1)].get() + delta);
						neighbor.check_superconduction(false);
					}
					
					let right = self.try_get_coords(row+1, col);
					if let Some(neighbor) = right && (wall || neighbor.wall.get()) && 
					neighbor.status.get() != TileStatus::Sealed {
						let delta = tile.temperature_share(neighbor, 0.1*(our_coefficient+neighbor.conduction_coefficient.get() as f32)/12.0);
						our_heat_delta -= delta;
						deltas[(row+1,col)].replace(deltas[(row+1,col)].get() + delta);
						neighbor.check_superconduction(false);
					}

					if col > 0 {
						let down = self.try_get_coords(row, col-1);
						if let Some(neighbor) = down && (wall || neighbor.wall.get()) &&
						neighbor.status.get() != TileStatus::Sealed {
							let delta = tile.temperature_share(neighbor, 0.1*(our_coefficient+neighbor.conduction_coefficient.get() as f32)/12.0);
							our_heat_delta -= delta;
							deltas[(row,col-1)].replace(deltas[(row,col-1)].get() + delta);
							neighbor.check_superconduction(false);
						}
					}
					
					if row > 0 {
						let left = self.try_get_coords(row-1, col);
						if let Some(neighbor) = left && (wall || neighbor.wall.get()) && 
						neighbor.status.get() != TileStatus::Sealed {
							let delta = tile.temperature_share(neighbor, 0.1*(our_coefficient+neighbor.conduction_coefficient.get() as f32)/12.0);
							our_heat_delta -= delta;
							deltas[(row-1,col)].replace(deltas[(row-1,col)].get() + delta);
							neighbor.check_superconduction(false);
						}
					}
					
					if tile.get_temperature() > T_0C {
						if let TileStatus::Exposed(idx) = tile.status.get()
							&& let Some(environment) = GOONMOS.read().unwrap().try_get_environment(idx as usize)
							&& (wall || environment.wall.get()) {
								our_heat_delta -= tile.temperature_share(&environment, 0.1*(our_coefficient+environment.conduction_coefficient.get() as f32)/12.0);
						} else {
							our_heat_delta -= tile.temperature_expose(2.7, 7.0, 0.1*(our_coefficient + 1.0)/12.0);
						}
					}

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
				let our_coefficient = tile.conduction_coefficient.get() as f32;

				let up = self.try_get_coords(row, col+1);
				if let Some(neighbor) = up && (wall || neighbor.wall.get()) && 
				neighbor.status.get() != TileStatus::Sealed {
					let delta = tile.temperature_share(neighbor, 0.1*(our_coefficient+neighbor.conduction_coefficient.get() as f32)/12.0);
					our_heat_delta -= delta;
					deltas[(row,col+1)].replace(deltas[(row,col+1)].get() + delta);
					neighbor.check_superconduction(false);
				}
				
				let right = self.try_get_coords(row+1, col);
				if let Some(neighbor) = right && (wall || neighbor.wall.get()) && 
				neighbor.status.get() != TileStatus::Sealed {
					let delta = tile.temperature_share(neighbor, 0.1*(our_coefficient+neighbor.conduction_coefficient.get() as f32)/12.0);
					our_heat_delta -= delta;
					deltas[(row+1,col)].replace(deltas[(row+1,col)].get() + delta);
					neighbor.check_superconduction(false);
				}

				if col > 0 {
					let down = self.try_get_coords(row, col-1);
					if let Some(neighbor) = down && (wall || neighbor.wall.get()) &&
					neighbor.status.get() != TileStatus::Sealed {
						let delta = tile.temperature_share(neighbor, 0.1*(our_coefficient+neighbor.conduction_coefficient.get() as f32)/12.0);
						our_heat_delta -= delta;
						deltas[(row,col-1)].replace(deltas[(row,col-1)].get() + delta);
						neighbor.check_superconduction(false);
					}
				}
				
				if row > 0 {
					let left = self.try_get_coords(row-1, col);
					if let Some(neighbor) = left && (wall || neighbor.wall.get()) && 
					neighbor.status.get() != TileStatus::Sealed {
						let delta = tile.temperature_share(neighbor, 0.1*(our_coefficient+neighbor.conduction_coefficient.get() as f32)/12.0);
						our_heat_delta -= delta;
						deltas[(row-1,col)].replace(deltas[(row-1,col)].get() + delta);
						neighbor.check_superconduction(false);
					}
				}
				
				if tile.get_temperature() > T_0C {
					if let TileStatus::Exposed(idx) = tile.status.get()
						&& let Some(environment) = GOONMOS.read().unwrap().try_get_environment(idx as usize)
						&& (wall || environment.wall.get()) {
							our_heat_delta -= tile.temperature_share(&environment, 0.1*(our_coefficient+environment.conduction_coefficient.get() as f32)/12.0);
					} else {
						our_heat_delta -= tile.temperature_expose(2.7, 7.0, 0.1*(our_coefficient + 1.0)/12.0);
					}
				}

				deltas[(row,col)].replace(our_heat_delta);
			}
		});

		self.tiles.flatten().par_iter().zip(deltas.flatten()).for_each(|(tile, delta)| {
			match tile.status.get() {
				TileStatus::Immutable => (),
				TileStatus::Sealed => (),
				_ => {
					tile.change_thermal_energy(delta.get());
					if tile.get_temperature() < MINIMUM_TEMPERATURE_FOR_SUPERCONDUCTION { tile.superconducting.replace(false); }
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
