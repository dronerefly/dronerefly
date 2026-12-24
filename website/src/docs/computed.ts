/**
 * The channels the model can work out, by id, and the section of the computed values that tells how. The reference of the
 * channels marks them with it.
 */
export const COMPUTED: Record<string, string> = {
  velocity_north: "velocity-north-and-east",
  velocity_east: "velocity-north-and-east",
  vertical_speed: "vertical-speed",
  horizontal_speed: "horizontal-speed-and-direction-of-travel",
  direction_of_travel: "horizontal-speed-and-direction-of-travel",
  distance_traveled: "distance-traveled",
  speed_3d: "3d-speed",
  battery_cell_imbalance: "cell-imbalance",
  battery_power: "battery-power",
  battery_energy_used: "battery-energy-used",
  distance_to_home: "distances-to-home-and-to-the-pilot",
  distance_to_pilot: "distances-to-home-and-to-the-pilot",
  distance_to_takeoff: "distance-to-takeoff",
  pid_sum_roll: "pid-sum",
  pid_sum_pitch: "pid-sum",
  pid_sum_yaw: "pid-sum",
  yaw_rate: "yaw-rate",
  horizontal_speed_setpoint: "speed-and-position-asked-for",
  position_error: "speed-and-position-asked-for",
  phase: "phase",
  height_above_ground: "the-ground",
  ground_height_above_takeoff: "the-ground",
  altitude_msl: "the-ground",
};
