// libquill_calls: the C API in include/quill_calls.h over tgcalls. This file
// holds the library-wide parts; calls, video and audio have their own files.
#include "quill_calls.h"

#include "Instance.h"
#include "group/GroupOpusDred.h"

#include "rtc_base/logging.h"

#include <opus/opus.h>

#include <algorithm>
#include <cstdlib>
#include <cstring>
#include <mutex>
#include <string>

namespace tgcalls {
class InstanceV2Impl;
class InstanceV2ReferenceImpl;
} // namespace tgcalls

namespace {

// The two V2 implementations Telegram Desktop registers (legacy 2.7.7
// InstanceImpl was dropped upstream in tgcalls).
const auto kRegisterV2 = tgcalls::Register<tgcalls::InstanceV2Impl>();
const auto kRegisterV2Reference = tgcalls::Register<tgcalls::InstanceV2ReferenceImpl>();

bool IsOpusAtLeast16() {
	const char *version = opus_get_version_string();
	if (!version) {
		return false;
	}
	// Format is "libopus X.Y..." (e.g. "libopus 1.6.1").
	const char *p = std::strchr(version, ' ');
	if (!p) {
		return false;
	}
	++p;
	char *end = nullptr;
	const long major = std::strtol(p, &end, 10);
	if (!end || *end != '.') {
		return false;
	}
	const long minor = std::strtol(end + 1, nullptr, 10);
	return major > 1 || (major == 1 && minor >= 6);
}

std::string JoinedVersionsAsTdesktopSends() {
	auto versions = tgcalls::Meta::Versions();
	auto result = std::string();
	for (auto i = versions.rbegin(); i != versions.rend(); ++i) {
		if (!result.empty()) {
			result += '\n';
		}
		result += *i;
	}
	return result;
}

class CallbackLogSink final : public webrtc::LogSink {
public:
	CallbackLogSink(qc_log_fn log, void *user) : _log(log), _user(user) {
	}

	using webrtc::LogSink::OnLogMessage;

	void OnLogMessage(const std::string &message, webrtc::LoggingSeverity severity) override {
		_log(_user, int32_t(severity), TrimmedLine(message).c_str());
	}

	void OnLogMessage(const std::string &message) override {
		_log(_user, QC_LOG_INFO, TrimmedLine(message).c_str());
	}

private:
	static std::string TrimmedLine(const std::string &message) {
		auto result = message;
		while (!result.empty() && (result.back() == '\n' || result.back() == '\r')) {
			result.pop_back();
		}
		return result;
	}

	qc_log_fn _log = nullptr;
	void *_user = nullptr;
};

std::mutex LogMutex;
std::unique_ptr<CallbackLogSink> LogSink;

} // namespace

extern "C" {

uint32_t qc_api_version(void) {
	return QC_API_VERSION;
}

int32_t qc_supports_opus_dred(void) {
	return (tgcalls::groupOpusDredAvailable() && opus_dred_get_size() > 0 && IsOpusAtLeast16()) ? 1 : 0;
}

const char *qc_library_versions(void) {
	static const auto versions = JoinedVersionsAsTdesktopSends();
	return versions.c_str();
}

int32_t qc_max_layer(void) {
	return tgcalls::Meta::MaxLayer();
}

void qc_string_free(char *string) {
	std::free(string);
}

void qc_set_log(qc_log_fn log, void *user, int32_t min_level) {
	std::lock_guard lock(LogMutex);
	if (LogSink) {
		// Waits out a line being delivered, so the old sink can go.
		webrtc::LogMessage::RemoveLogToStream(LogSink.get());
		LogSink = nullptr;
	}
	if (!log) {
		return;
	}
	// Quill's sink is the only place WebRTC writes to.
	webrtc::LogMessage::LogToDebug(webrtc::LS_NONE);
	webrtc::LogMessage::SetLogToStderr(false);
	const auto severity = webrtc::LoggingSeverity(std::clamp(min_level, int32_t(QC_LOG_VERBOSE), int32_t(QC_LOG_ERROR)));
	LogSink = std::make_unique<CallbackLogSink>(log, user);
	webrtc::LogMessage::AddLogToStream(LogSink.get(), severity);
}

} // extern "C"
