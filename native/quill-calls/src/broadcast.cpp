// Clean-room MIT broadcast playback controller and FFmpeg segment decoder
// for Quill's qc_group_* broadcast API (live streams, RTMP channel streams,
// and live stories).
//
// Copyright (c) Quill contributors. Licensed under the MIT License.
#include "broadcast.h"

extern "C" {
#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libavutil/channel_layout.h>
#include <libavutil/imgutils.h>
#include <libavutil/mem.h>
#include <libavutil/opt.h>
#include <libswresample/swresample.h>
#include <libswscale/swscale.h>
}

#include <algorithm>
#include <cmath>
#include <cstring>

namespace quill_calls {
namespace {

constexpr int64_t kUnifiedPartDurationMs = 1000;
constexpr int64_t kAudioPartDurationMs = 500;
constexpr size_t kMaxInFlightParts = 2;
constexpr size_t kMaxQueuedAudioSamples = QC_AUDIO_RATE * 6; // 6 seconds cap
constexpr size_t kMaxQueuedVideoFrames = 120;
constexpr auto kRetryTimeDelay = std::chrono::milliseconds(1000);
constexpr auto kNotReadyDelay = std::chrono::milliseconds(200);
constexpr auto kLevelEmitInterval = std::chrono::milliseconds(100);
constexpr int kAvioBufferSize = 32 * 1024;
constexpr const char *kUnifiedEndpoint = "unified";

struct MemoryReader {
	const uint8_t *data = nullptr;
	size_t size = 0;
	size_t pos = 0;
};

int ReadMemoryPacket(void *opaque, uint8_t *buf, int bufSize) {
	auto *reader = static_cast<MemoryReader *>(opaque);
	if (!reader || !buf || bufSize <= 0 || reader->pos >= reader->size) {
		return AVERROR_EOF;
	}
	const size_t remaining = reader->size - reader->pos;
	const size_t toRead = std::min(remaining, static_cast<size_t>(bufSize));
	std::memcpy(buf, reader->data + reader->pos, toRead);
	reader->pos += toRead;
	return static_cast<int>(toRead);
}

int64_t SeekMemoryPacket(void *opaque, int64_t offset, int whence) {
	auto *reader = static_cast<MemoryReader *>(opaque);
	if (!reader) {
		return AVERROR(EINVAL);
	}
	if (whence == AVSEEK_SIZE) {
		return static_cast<int64_t>(reader->size);
	}
	int64_t target = 0;
	switch (whence & ~AVSEEK_FORCE) {
	case SEEK_SET:
		target = offset;
		break;
	case SEEK_CUR:
		target = static_cast<int64_t>(reader->pos) + offset;
		break;
	case SEEK_END:
		target = static_cast<int64_t>(reader->size) + offset;
		break;
	default:
		return AVERROR(EINVAL);
	}
	if (target < 0 || static_cast<size_t>(target) > reader->size) {
		return AVERROR(EINVAL);
	}
	reader->pos = static_cast<size_t>(target);
	return target;
}

struct AvFormatCloser {
	void operator()(AVFormatContext *ctx) const {
		if (ctx) {
			avformat_close_input(&ctx);
		}
	}
};

struct AvioFreer {
	void operator()(AVIOContext *ctx) const {
		if (ctx) {
			av_freep(&ctx->buffer);
			avio_context_free(&ctx);
		}
	}
};

struct AvCodecFreer {
	void operator()(AVCodecContext *ctx) const {
		if (ctx) {
			avcodec_free_context(&ctx);
		}
	}
};

struct AvFrameFreer {
	void operator()(AVFrame *frame) const {
		if (frame) {
			av_frame_free(&frame);
		}
	}
};

struct AvPacketFreer {
	void operator()(AVPacket *pkt) const {
		if (pkt) {
			av_packet_free(&pkt);
		}
	}
};

struct SwrFreer {
	void operator()(SwrContext *swr) const {
		if (swr) {
			swr_free(&swr);
		}
	}
};

struct SwsFreer {
	void operator()(SwsContext *sws) const {
		if (sws) {
			sws_freeContext(sws);
		}
	}
};

using FormatPtr = std::unique_ptr<AVFormatContext, AvFormatCloser>;
using AvioPtr = std::unique_ptr<AVIOContext, AvioFreer>;
using CodecPtr = std::unique_ptr<AVCodecContext, AvCodecFreer>;
using FramePtr = std::unique_ptr<AVFrame, AvFrameFreer>;
using PacketPtr = std::unique_ptr<AVPacket, AvPacketFreer>;
using SwrPtr = std::unique_ptr<SwrContext, SwrFreer>;
using SwsPtr = std::unique_ptr<SwsContext, SwsFreer>;

CodecPtr OpenDecoder(const AVStream *stream) {
	if (!stream || !stream->codecpar) {
		return nullptr;
	}
	const AVCodec *codec = avcodec_find_decoder(stream->codecpar->codec_id);
	if (!codec) {
		return nullptr;
	}
	CodecPtr ctx(avcodec_alloc_context3(codec));
	if (!ctx) {
		return nullptr;
	}
	if (avcodec_parameters_to_context(ctx.get(), stream->codecpar) < 0) {
		return nullptr;
	}
	ctx->thread_count = 2;
	if (avcodec_open2(ctx.get(), codec, nullptr) < 0) {
		return nullptr;
	}
	return ctx;
}

void AppendResampledAudio(
		SwrContext *swr,
		const AVFrame *frame,
		std::vector<int16_t> &out) {
	if (!swr || !frame || frame->nb_samples <= 0) {
		return;
	}
	const int64_t delay = swr_get_delay(swr, frame->sample_rate > 0 ? frame->sample_rate : QC_AUDIO_RATE);
	const int64_t outSamples = av_rescale_rnd(
		delay + frame->nb_samples,
		QC_AUDIO_RATE,
		frame->sample_rate > 0 ? frame->sample_rate : QC_AUDIO_RATE,
		AV_ROUND_UP);
	if (outSamples <= 0) {
		return;
	}
	const size_t prevSize = out.size();
	out.resize(prevSize + static_cast<size_t>(outSamples));
	uint8_t *dstData[1] = { reinterpret_cast<uint8_t *>(out.data() + prevSize) };
	const int converted = swr_convert(
		swr,
		dstData,
		static_cast<int>(outSamples),
		const_cast<const uint8_t **>(frame->extended_data),
		frame->nb_samples);
	if (converted > 0) {
		out.resize(prevSize + static_cast<size_t>(converted));
	} else {
		out.resize(prevSize);
	}
}

bool ExtractI420Frame(
		const AVFrame *frame,
		AVRational timeBase,
		SwsPtr &sws,
		int &swsW,
		int &swsH,
		AVPixelFormat &swsFmt,
		DecodedVideoFrame &out) {
	if (!frame || frame->width <= 0 || frame->height <= 0) {
		return false;
	}
	const int w = frame->width;
	const int h = frame->height;
	const int cw = (w + 1) / 2;
	const int ch = (h + 1) / 2;

	out.width = w;
	out.height = h;
	out.stride_y = w;
	out.stride_u = cw;
	out.stride_v = cw;
	out.y.resize(static_cast<size_t>(w) * static_cast<size_t>(h));
	out.u.resize(static_cast<size_t>(cw) * static_cast<size_t>(ch));
	out.v.resize(static_cast<size_t>(cw) * static_cast<size_t>(ch));

	const int64_t rawPts = (frame->best_effort_timestamp != AV_NOPTS_VALUE)
		? frame->best_effort_timestamp
		: (frame->pts != AV_NOPTS_VALUE ? frame->pts : 0);
	out.pts_us = av_rescale_q(rawPts, timeBase, AVRational{1, 1000000});

	const auto srcFmt = static_cast<AVPixelFormat>(frame->format);
	if (srcFmt == AV_PIX_FMT_YUV420P || srcFmt == AV_PIX_FMT_YUVJ420P) {
		for (int row = 0; row < h; ++row) {
			std::memcpy(out.y.data() + static_cast<size_t>(row) * w,
				frame->data[0] + static_cast<ptrdiff_t>(row) * frame->linesize[0],
				static_cast<size_t>(w));
		}
		for (int row = 0; row < ch; ++row) {
			std::memcpy(out.u.data() + static_cast<size_t>(row) * cw,
				frame->data[1] + static_cast<ptrdiff_t>(row) * frame->linesize[1],
				static_cast<size_t>(cw));
			std::memcpy(out.v.data() + static_cast<size_t>(row) * cw,
				frame->data[2] + static_cast<ptrdiff_t>(row) * frame->linesize[2],
				static_cast<size_t>(cw));
		}
		return true;
	}

	if (!sws || swsW != w || swsH != h || swsFmt != srcFmt) {
		sws.reset(sws_getContext(
			w, h, srcFmt,
			w, h, AV_PIX_FMT_YUV420P,
			SWS_BILINEAR, nullptr, nullptr, nullptr));
		swsW = w;
		swsH = h;
		swsFmt = srcFmt;
	}
	if (!sws) {
		return false;
	}
	uint8_t *dstData[4] = { out.y.data(), out.u.data(), out.v.data(), nullptr };
	int dstLinesize[4] = { w, cw, cw, 0 };
	const int scaled = sws_scale(sws.get(), frame->data, frame->linesize, 0, h, dstData, dstLinesize);
	return scaled > 0;
}

} // namespace

DecodedSegment DecodeBroadcastSegment(const uint8_t *data, size_t length) {
	DecodedSegment result;
	if (!data || length == 0) {
		return result;
	}

	MemoryReader reader{data, length, 0};
	auto *avioBuf = static_cast<uint8_t *>(av_malloc(kAvioBufferSize));
	if (!avioBuf) {
		return result;
	}
	AvioPtr avio(avio_alloc_context(
		avioBuf,
		kAvioBufferSize,
		0,
		&reader,
		&ReadMemoryPacket,
		nullptr,
		&SeekMemoryPacket));
	if (!avio) {
		av_free(avioBuf);
		return result;
	}

	AVFormatContext *rawFmt = avformat_alloc_context();
	if (!rawFmt) {
		return result;
	}
	rawFmt->pb = avio.get();
	rawFmt->flags |= AVFMT_FLAG_CUSTOM_IO;

	if (avformat_open_input(&rawFmt, nullptr, nullptr, nullptr) < 0) {
		// avformat_open_input frees rawFmt on failure.
		return result;
	}
	FormatPtr fmt(rawFmt);

	if (avformat_find_stream_info(fmt.get(), nullptr) < 0) {
		return result;
	}

	const int audioIdx = av_find_best_stream(fmt.get(), AVMEDIA_TYPE_AUDIO, -1, -1, nullptr, 0);
	const int videoIdx = av_find_best_stream(fmt.get(), AVMEDIA_TYPE_VIDEO, -1, -1, nullptr, 0);

	CodecPtr audioDec = (audioIdx >= 0) ? OpenDecoder(fmt->streams[audioIdx]) : nullptr;
	CodecPtr videoDec = (videoIdx >= 0) ? OpenDecoder(fmt->streams[videoIdx]) : nullptr;

	SwrPtr swr;
	if (audioDec) {
		AVChannelLayout outLayout = AV_CHANNEL_LAYOUT_MONO;
		AVChannelLayout inLayout{};
		if (audioDec->ch_layout.nb_channels > 0) {
			av_channel_layout_copy(&inLayout, &audioDec->ch_layout);
		} else {
			av_channel_layout_default(&inLayout, 1);
		}
		SwrContext *rawSwr = nullptr;
		const int sr = audioDec->sample_rate > 0 ? audioDec->sample_rate : QC_AUDIO_RATE;
		if (swr_alloc_set_opts2(
				&rawSwr,
				&outLayout,
				AV_SAMPLE_FMT_S16,
				QC_AUDIO_RATE,
				&inLayout,
				audioDec->sample_fmt,
				sr,
				0,
				nullptr) == 0 && rawSwr && swr_init(rawSwr) == 0) {
			swr.reset(rawSwr);
		} else if (rawSwr) {
			swr_free(&rawSwr);
		}
		av_channel_layout_uninit(&inLayout);
		av_channel_layout_uninit(&outLayout);
	}

	PacketPtr pkt(av_packet_alloc());
	FramePtr frame(av_frame_alloc());
	if (!pkt || !frame) {
		return result;
	}

	SwsPtr sws;
	int swsW = 0;
	int swsH = 0;
	AVPixelFormat swsFmt = AV_PIX_FMT_NONE;

	auto drainAudio = [&]() {
		if (!audioDec || !swr) {
			return;
		}
		while (avcodec_receive_frame(audioDec.get(), frame.get()) == 0) {
			AppendResampledAudio(swr.get(), frame.get(), result.audio_pcm_48k_mono);
			av_frame_unref(frame.get());
		}
	};

	auto drainVideo = [&]() {
		if (!videoDec || videoIdx < 0) {
			return;
		}
		const AVRational tb = fmt->streams[videoIdx]->time_base;
		while (avcodec_receive_frame(videoDec.get(), frame.get()) == 0) {
			DecodedVideoFrame decoded;
			if (ExtractI420Frame(frame.get(), tb, sws, swsW, swsH, swsFmt, decoded)) {
				result.video_frames.push_back(std::move(decoded));
			}
			av_frame_unref(frame.get());
		}
	};

	while (av_read_frame(fmt.get(), pkt.get()) >= 0) {
		if (pkt->stream_index == audioIdx && audioDec) {
			if (avcodec_send_packet(audioDec.get(), pkt.get()) >= 0) {
				drainAudio();
			}
		} else if (pkt->stream_index == videoIdx && videoDec) {
			if (avcodec_send_packet(videoDec.get(), pkt.get()) >= 0) {
				drainVideo();
			}
		}
		av_packet_unref(pkt.get());
	}

	// Flush decoders.
	if (audioDec) {
		avcodec_send_packet(audioDec.get(), nullptr);
		drainAudio();
	}
	if (videoDec) {
		avcodec_send_packet(videoDec.get(), nullptr);
		drainVideo();
	}

	return result;
}

BroadcastController::BroadcastController(
		std::shared_ptr<CallbackGuard> guard,
		qc_group_callbacks callbacks,
		NextRequestIdFn nextRequestId,
		NetworkStateFn onNetworkState)
: _guard(std::move(guard))
, _callbacks(callbacks)
, _nextRequestId(std::move(nextRequestId))
, _onNetworkState(std::move(onNetworkState)) {
	_worker = std::thread([this] { workerLoop(); });
}

BroadcastController::~BroadcastController() {
	{
		std::lock_guard lock(_mutex);
		_shutdown = true;
		_stage = Stage::Stopped;
		_pendingTimeId = 0;
		_pendingParts.clear();
		_videoQueue.clear();
	}
	_cv.notify_all();
	if (_worker.joinable()) {
		_worker.join();
	}
}

void BroadcastController::start(bool unified) {
	std::vector<uint64_t> cancelled;
	{
		std::lock_guard lock(_mutex);
		if (_stage != Stage::Stopped && _unified == unified) {
			return;
		}
		cancelPendingLocked(cancelled);
		_unified = unified;
		_stage = Stage::NeedTime;
		_connected = false;
		_nextTimestampMs = 0;
		_retryAt = std::chrono::steady_clock::time_point{};
		_videoQueue.clear();
	}
	{
		std::lock_guard audioLock(_audioMutex);
		_audioQueue.clear();
	}
	emitCancelled(cancelled);
	_cv.notify_all();
}

void BroadcastController::stop(bool notifyCancel) {
	std::vector<uint64_t> cancelled;
	bool wasConnected = false;
	{
		std::lock_guard lock(_mutex);
		if (_stage == Stage::Stopped) {
			return;
		}
		wasConnected = _connected;
		cancelPendingLocked(cancelled);
		_stage = Stage::Stopped;
		_connected = false;
		_nextTimestampMs = 0;
		_videoQueue.clear();
	}
	{
		std::lock_guard audioLock(_audioMutex);
		_audioQueue.clear();
	}
	if (notifyCancel) {
		emitCancelled(cancelled);
	}
	if (wasConnected) {
		emitNetworkState(false);
	}
	_cv.notify_all();
}

bool BroadcastController::active() const {
	std::lock_guard lock(_mutex);
	return _stage != Stage::Stopped;
}

void BroadcastController::setVolume(uint32_t ssrc, double volume) {
	// Stream playback uses ssrc 1 (tdesktop convention) or 0 (global).
	if (ssrc == 1 || ssrc == 0) {
		_volume.store(std::clamp(volume, 0.0, 2.0), std::memory_order_relaxed);
	}
}

void BroadcastController::setRequestedVideo(std::vector<RequestedVideo> channels) {
	std::lock_guard lock(_mutex);
	_requestedVideo = std::move(channels);
	_cv.notify_all();
}

void BroadcastController::addIncomingVideo(const std::string &endpoint) {
	std::lock_guard lock(_mutex);
	_videoEndpoints.insert(endpoint);
}

void BroadcastController::removeIncomingVideo(const std::string &endpoint) {
	std::lock_guard lock(_mutex);
	_videoEndpoints.erase(endpoint);
}

bool BroadcastController::answerCurrentTime(uint64_t requestId, int64_t timestampMs) {
	{
		std::lock_guard lock(_mutex);
		if (_stage != Stage::WaitingTime || _pendingTimeId != requestId) {
			return false;
		}
		_pendingTimeId = 0;
		if (timestampMs <= 0) {
			_stage = Stage::NeedTime;
			_retryAt = std::chrono::steady_clock::now() + kRetryTimeDelay;
		} else {
			const int64_t period = _unified ? kUnifiedPartDurationMs : kAudioPartDurationMs;
			_nextTimestampMs = (timestampMs / period) * period;
			_stage = Stage::Streaming;
			_retryAt = std::chrono::steady_clock::time_point{};
		}
	}
	_cv.notify_all();
	return true;
}

bool BroadcastController::answerBroadcastPart(
		uint64_t requestId,
		int32_t status,
		int64_t timestampMs,
		double /*responseTime*/,
		const uint8_t *data,
		size_t length) {
	PendingPart part;
	{
		std::lock_guard lock(_mutex);
		const auto it = _pendingParts.find(requestId);
		if (it == _pendingParts.end()) {
			return false;
		}
		part = std::move(it->second);
		_pendingParts.erase(it);
		if (_stage != Stage::Streaming) {
			return true;
		}
	}

	if (status == QC_BROADCAST_PART_RESYNC_NEEDED) {
		std::vector<uint64_t> cancelled;
		{
			std::lock_guard lock(_mutex);
			if (_stage == Stage::Streaming) {
				cancelPendingLocked(cancelled);
				_stage = Stage::NeedTime;
				_retryAt = std::chrono::steady_clock::now() + kNotReadyDelay;
			}
		}
		emitCancelled(cancelled);
		_cv.notify_all();
		return true;
	}

	if (status == QC_BROADCAST_PART_NOT_READY) {
		{
			std::lock_guard lock(_mutex);
			if (_stage == Stage::Streaming) {
				if (part.timestamp_ms < _nextTimestampMs) {
					_nextTimestampMs = part.timestamp_ms;
				}
				_retryAt = std::chrono::steady_clock::now() + kNotReadyDelay;
			}
		}
		_cv.notify_all();
		return true;
	}

	// QC_BROADCAST_PART_SUCCESS: decode segment off the lock.
	DecodedSegment decoded;
	if (data && length > 0) {
		decoded = DecodeBroadcastSegment(data, length);
	}

	if (!decoded.audio_pcm_48k_mono.empty()) {
		std::lock_guard audioLock(_audioMutex);
		_audioQueue.insert(
			_audioQueue.end(),
			decoded.audio_pcm_48k_mono.begin(),
			decoded.audio_pcm_48k_mono.end());
		if (_audioQueue.size() > kMaxQueuedAudioSamples) {
			const size_t excess = _audioQueue.size() - kMaxQueuedAudioSamples;
			_audioQueue.erase(_audioQueue.begin(), _audioQueue.begin() + static_cast<ptrdiff_t>(excess));
		}
	}

	bool becameConnected = false;
	{
		std::lock_guard lock(_mutex);
		if (_stage == Stage::Streaming) {
			if (!_connected) {
				_connected = true;
				becameConnected = true;
			}
			if (timestampMs > 0 && timestampMs + part.duration_ms > _nextTimestampMs) {
				_nextTimestampMs = timestampMs + part.duration_ms;
			}
			if (!decoded.video_frames.empty()) {
				const auto now = std::chrono::steady_clock::now();
				const int64_t basePts = decoded.video_frames.front().pts_us;
				const std::string ep = part.endpoint.empty() ? std::string(kUnifiedEndpoint) : part.endpoint;
				for (auto &vf : decoded.video_frames) {
					const int64_t deltaUs = std::max<int64_t>(0, vf.pts_us - basePts);
					_videoQueue.push_back(QueuedVideo{
						.endpoint = ep,
						.due = now + std::chrono::microseconds(deltaUs),
						.frame = std::move(vf),
					});
				}
				while (_videoQueue.size() > kMaxQueuedVideoFrames) {
					_videoQueue.pop_front();
				}
			}
		}
	}

	if (becameConnected) {
		emitNetworkState(true);
	}
	_cv.notify_all();
	return true;
}

void BroadcastController::mixPlayout(
		int16_t *samples,
		size_t framesPerChannel,
		size_t channels,
		uint32_t /*sampleRate*/) {
	if (!samples || framesPerChannel == 0 || channels == 0) {
		return;
	}
	const double vol = _volume.load(std::memory_order_relaxed);
	double energySum = 0.0;
	size_t mixedCount = 0;

	{
		std::lock_guard audioLock(_audioMutex);
		if (_audioQueue.empty()) {
			return;
		}
		mixedCount = std::min(framesPerChannel, _audioQueue.size());
		for (size_t i = 0; i < mixedCount; ++i) {
			const double s = static_cast<double>(_audioQueue[i]) * vol;
			energySum += s * s;
			for (size_t ch = 0; ch < channels; ++ch) {
				const size_t idx = i * channels + ch;
				const int32_t sum = static_cast<int32_t>(samples[idx]) + static_cast<int32_t>(s);
				samples[idx] = static_cast<int16_t>(std::clamp(sum, -32768, 32767));
			}
		}
		_audioQueue.erase(_audioQueue.begin(), _audioQueue.begin() + static_cast<ptrdiff_t>(mixedCount));
	}

	if (mixedCount > 0) {
		const auto now = std::chrono::steady_clock::now();
		if (now - _lastLevelEmit >= kLevelEmitInterval) {
			_lastLevelEmit = now;
			const float rms = static_cast<float>(std::sqrt(energySum / static_cast<double>(mixedCount)) / 32768.0);
			emitAudioLevel(std::clamp(rms, 0.0f, 1.0f));
		}
	}
}

void BroadcastController::workerLoop() {
	while (true) {
		uint64_t timeReqToSend = 0;
		std::vector<PendingPart> partsToSend;
		std::vector<QueuedVideo> videosDue;
		auto waitUntil = std::chrono::steady_clock::time_point::max();

		{
			std::unique_lock lock(_mutex);
			if (_shutdown) {
				return;
			}
			const auto now = std::chrono::steady_clock::now();

			// Drain any due video frames.
			while (!_videoQueue.empty() && _videoQueue.front().due <= now) {
				videosDue.push_back(std::move(_videoQueue.front()));
				_videoQueue.pop_front();
			}
			if (!_videoQueue.empty()) {
				waitUntil = std::min(waitUntil, _videoQueue.front().due);
			}

			if (_stage == Stage::NeedTime) {
				if (_retryAt > now) {
					waitUntil = std::min(waitUntil, _retryAt);
				} else {
					_pendingTimeId = _nextRequestId();
					_stage = Stage::WaitingTime;
					timeReqToSend = _pendingTimeId;
				}
			} else if (_stage == Stage::Streaming) {
				if (_retryAt > now) {
					waitUntil = std::min(waitUntil, _retryAt);
				} else if (_pendingParts.size() < kMaxInFlightParts) {
					const int64_t period = _unified ? kUnifiedPartDurationMs : kAudioPartDurationMs;
					const int64_t ts = _nextTimestampMs;
					_nextTimestampMs += period;

					if (_unified) {
						int32_t quality = QC_GROUP_QUALITY_FULL;
						for (const auto &v : _requestedVideo) {
							if (v.endpoint == kUnifiedEndpoint) {
								quality = v.max_quality;
								break;
							}
						}
						const uint64_t id = _nextRequestId();
						PendingPart part{
							.request_id = id,
							.timestamp_ms = ts,
							.duration_ms = period,
							.is_video = true,
							.video_channel = 1,
							.video_quality = quality,
							.endpoint = kUnifiedEndpoint,
						};
						_pendingParts.emplace(id, part);
						partsToSend.push_back(std::move(part));
					} else {
						const uint64_t id = _nextRequestId();
						PendingPart audioPart{
							.request_id = id,
							.timestamp_ms = ts,
							.duration_ms = period,
							.is_video = false,
							.video_channel = 0,
							.video_quality = 0,
							.endpoint = {},
						};
						_pendingParts.emplace(id, audioPart);
						partsToSend.push_back(std::move(audioPart));
					}
				}
			}

			if (timeReqToSend == 0 && partsToSend.empty() && videosDue.empty()) {
				if (waitUntil == std::chrono::steady_clock::time_point::max()) {
					_cv.wait(lock);
				} else {
					_cv.wait_until(lock, waitUntil);
				}
				continue;
			}
		}

		for (const auto &due : videosDue) {
			bool subscribed = false;
			{
				std::lock_guard lock(_mutex);
				subscribed = _videoEndpoints.contains(due.endpoint);
			}
			if (subscribed) {
				emitVideoFrame(due.endpoint, due.frame);
			}
		}

		if (timeReqToSend != 0) {
			const auto c = _callbacks;
			_guard->run([&] {
				if (c.request_current_time) {
					c.request_current_time(c.user, timeReqToSend);
				}
			});
		}

		for (const auto &part : partsToSend) {
			const auto c = _callbacks;
			const auto cPart = qc_group_broadcast_part{
				.timestamp_ms = part.timestamp_ms,
				.duration_ms = part.duration_ms,
				.is_video = part.is_video ? 1 : 0,
				.video_channel = part.video_channel,
				.video_quality = part.video_quality,
			};
			_guard->run([&] {
				if (c.request_broadcast_part) {
					c.request_broadcast_part(c.user, part.request_id, &cPart);
				}
			});
		}
	}
}

void BroadcastController::cancelPendingLocked(std::vector<uint64_t> &cancelledIds) {
	if (_pendingTimeId != 0) {
		cancelledIds.push_back(_pendingTimeId);
		_pendingTimeId = 0;
	}
	for (const auto &[id, _] : _pendingParts) {
		cancelledIds.push_back(id);
	}
	_pendingParts.clear();
}

void BroadcastController::emitCancelled(const std::vector<uint64_t> &ids) {
	if (ids.empty()) {
		return;
	}
	const auto c = _callbacks;
	for (const uint64_t id : ids) {
		_guard->run([&] {
			if (c.request_cancelled) {
				c.request_cancelled(c.user, id);
			}
		});
	}
}

void BroadcastController::emitNetworkState(bool connected) {
	if (_onNetworkState) {
		_onNetworkState(connected);
	}
}

void BroadcastController::emitAudioLevel(float level) {
	const auto c = _callbacks;
	const auto update = qc_group_level{
		.ssrc = 1,
		.level = level,
		.voice = level > 0.01f ? 1 : 0,
	};
	_guard->run([&] {
		if (c.audio_levels) {
			c.audio_levels(c.user, &update, 1);
		}
	});
}

void BroadcastController::emitVideoFrame(const std::string &endpoint, const DecodedVideoFrame &frame) {
	const auto c = _callbacks;
	const auto cFrame = qc_video_frame{
		.width = frame.width,
		.height = frame.height,
		.rotation = 0,
		.timestamp_us = frame.pts_us,
		.y = frame.y.data(),
		.u = frame.u.data(),
		.v = frame.v.data(),
		.stride_y = frame.stride_y,
		.stride_u = frame.stride_u,
		.stride_v = frame.stride_v,
	};
	_guard->run([&] {
		if (c.incoming_video) {
			c.incoming_video(c.user, endpoint.c_str(), &cFrame);
		}
	});
}

} // namespace quill_calls
