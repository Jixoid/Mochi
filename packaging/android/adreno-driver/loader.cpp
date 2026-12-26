// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın

// Opens the system's Vulkan loader with the Turnip driver of this package behind it.
#include <adrenotools/driver.h>
#include <android/log.h>
#include <dlfcn.h>
#include <string>

extern "C" __attribute__((visibility("default"))) void *mochi_open_vulkan() {
	Dl_info info{};
	if (!dladdr(reinterpret_cast<void *>(&mochi_open_vulkan), &info) || !info.dli_fname) return nullptr;
	std::string dir{info.dli_fname};
	dir.resize(dir.rfind('/') + 1);
	void *vulkan = adrenotools_open_libvulkan(RTLD_NOW, ADRENOTOOLS_DRIVER_CUSTOM, nullptr, dir.c_str(), dir.c_str(), "libvulkan_freedreno.so", nullptr, nullptr);
	__android_log_print(ANDROID_LOG_INFO, "Mochi", "Turnip from %s: %s", dir.c_str(), vulkan ? "opened" : "failed");
	return vulkan ? dlsym(vulkan, "vkGetInstanceProcAddr") : nullptr;
}
