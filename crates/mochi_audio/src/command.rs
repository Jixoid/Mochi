// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use crate::{BusEffect, BusGraph, BusState, Listener, Voice, VoiceParams};


/// Identifies a voice; the generation makes handles of finished voices stale instead of aliasing new ones.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct VoiceHandle {
	pub(crate) slot: u32,
	pub(crate) generation: u32,
}


/// Game thread -> audio thread.
pub enum Command {
	AddVoice { handle: VoiceHandle, voice: Box<Voice> },
	Pause(VoiceHandle),
	Resume(VoiceHandle),
	Stop(VoiceHandle),
	SetParams(VoiceHandle, VoiceParams),
	StopAll,
	SetListener(Listener),
	SetBusState(usize, BusState),
	ConfigureEffect { bus: usize, index: usize, effect: BusEffect },
	ReplaceGraph(Box<BusGraph>),
	SetOutputFormat { sample_rate: u32, channels: u16 },
}

/// Audio thread -> game thread. Carries owned allocations back so they are freed off the audio thread.
pub enum Event {
	VoiceEnded(VoiceHandle, Box<Voice>),
	GraphRetired(Box<BusGraph>),
	EffectRetired(BusEffect),
}
