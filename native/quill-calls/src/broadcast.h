// Clean-room MIT broadcast playback controller and FFmpeg segment decoder
// for Quill's qc_group_* broadcast API (live streams, RTMP channel streams,
// and live stories).
//
// Copyright (c) Quill contributors. Licensed under the MIT License.
#pragma once

#include "guard.h"
#include "quill_calls.h"

#include <atomic>
#include <chrono>
#include <condition_variable>
#include <cstdint>
#include <deque>
#include <functional>
#include <map>
#include <memory>
#include <mutex>
#include <set>
#include <string>
#include <thread>
#include <vector>

namespace quill_calls {

// Decoded I420 video frame queued for paced delivery.
struct DecodedVideoFrame {
	int32_t width = 0;
	int32_t height = 0;
	int64_t pts_us = 0;
	std::vector<uint8_t> y;
	std::vector<uint8_t> u;
	std::vector<uint8_t> v;
	int32_t stride_y = 0;
	int32_t stride_u = 0;
	int32_t stride_v = 0;
};

// Decoded media from a single broadcast segment.
struct DecodedSegment {
	std::vector<int16_t> audio_pcm_48k_mono;
	std::vector<DecodedVideoFrame> video_frames;
};

// Clean-room FFmpeg in-memory demuxer/decoder for a single broadcast segment.
// Safe to call with arbitrary/corrupt bytes; returns an empty segment on error.
DecodedSegment DecodeBroadcastSegment(const uint8_t *data, size_t length);

class BroadcastController final {
public:
	struct RequestedVideo {
		std::string endpoint;
		int32_t channel = 1;
		int32_t min_quality = QC_GROUP_QUALITY_THUMBNAIL;
		int32_t max_quality = QC_GROUP_QUALITY_FULL;
	};

	using NextRequestIdFn = std::function<uint64_t()>;
	using NetworkStateFn = std::function<void(bool connected)>;

	BroadcastController(
		std::shared_ptr<CallbackGuard> guard,
		qc_group_callbacks callbacks,
		NextRequestIdFn nextRequestId,
		NetworkStateFn onNetworkState);
	~BroadcastController();

	BroadcastController(const BroadcastController &) = delete;
	BroadcastController &operator=(const BroadcastController &) = delete;

	void start(bool unified);
	void stop(bool notifyCancel);
	bool active() const;

	void setVolume(uint32_t ssrc, double volume);
	void setRequestedVideo(std::vector<RequestedVideo> channels);
	void addIncomingVideo(const std::string &endpoint);
	void removeIncomingVideo(const std::string &endpoint);

	// Answers from Quill (may be called from any thread).
	bool answerCurrentTime(uint64_t requestId, int64_t timestampMs);
	bool answerBroadcastPart(
		uint64_t requestId,
		int32_t status,
		int64_t timestampMs,
		double responseTime,
		const uint8_t *data,
		size_t length);

	// Called from tgcalls' playout hook (48 kHz mono or multi-channel S16).
	// Mixes queued broadcast audio into `samples` with saturation.
	void mixPlayout(int16_t *samples, size_t framesPerChannel, size_t channels, uint32_t sampleRate);

private:
	enum class Stage {
		Stopped,
		NeedTime,
		WaitingTime,
		Streaming,
	};

	struct PendingPart {
		uint64_t request_id = 0;
		int64_t timestamp_ms = 0;
		int64_t duration_ms = 1000;
		bool is_video = false;
		int32_t video_channel = 0;
		int32_t video_quality = 0;
		std::string endpoint;
	};

	struct QueuedVideo {
		std::string endpoint;
		std::chrono::steady_clock::time_point due;
		DecodedVideoFrame frame;
	};

	void workerLoop();
	void cancelPendingLocked(std::vector<uint64_t> &cancelledIds);
	void emitCancelled(const std::vector<uint64_t> &ids);
	void emitNetworkState(bool connected);
	void emitAudioLevel(float level);
	void emitVideoFrame(const std::string &endpoint, const DecodedVideoFrame &frame);

	const std::shared_ptr<CallbackGuard> _guard;
	const qc_group_callbacks _callbacks;
	const NextRequestIdFn _nextRequestId;
	const NetworkStateFn _onNetworkState;

	mutable std::mutex _mutex;
	std::condition_variable _cv;
	std::thread _worker;
	bool _shutdown = false;
	Stage _stage = Stage::Stopped;
	bool _unified = false;
	bool _connected = false;

	uint64_t _pendingTimeId = 0;
	int64_t _nextTimestampMs = 0;
	std::chrono::steady_clock::time_point _retryAt{};
	std::map<uint64_t, PendingPart> _pendingParts;

	std::vector<RequestedVideo> _requestedVideo;
	std::set<std::string> _videoEndpoints;
	std::deque<QueuedVideo> _videoQueue;

	std::mutex _audioMutex;
	std::deque<int16_t> _audioQueue;
	std::atomic<double> _volume{1.0};
	std::chrono::steady_clock::time_point _lastLevelEmit{};
};

} // namespace quill_calls
