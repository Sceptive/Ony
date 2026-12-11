// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

// The sound backend where none is needed: FreeRDP's own rdpsnd backends play the session's
// sound (PulseAudio, ALSA, OSS), so nothing is registered and the add-in lookup stays
// FreeRDP's. RDPSound.c, the AudioQueue backend this stands in for, exists because
// FreeRDP's macOS backend cannot be loaded under the Hardened Runtime; see RDPSound.h.
//
// rdpcore_set_sound adds the rdpsnd channel without a subsystem where this file is built,
// which is what leaves the choice of backend to FreeRDP.

#include "RDPSound.h"

void rdpsound_register_provider(void) {}
