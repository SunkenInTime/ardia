#include "ardia/desktop/ac_desktop_clipboard.h"

#include <cstdint>
#include <span>
#include <string>
#include <utility>
#include <vector>

#include "ardia/desktop/ac_desktop_engine_api.h"
#include "base/base64.h"
#include "base/functional/bind.h"
#include "base/location.h"
#include "base/numerics/byte_conversions.h"
#include "base/strings/utf_string_conversions.h"
#include "base/task/single_thread_task_runner.h"
#include "third_party/skia/include/core/SkBitmap.h"
#include "ui/base/clipboard/clipboard.h"
#include "ui/base/clipboard/scoped_clipboard_writer.h"
#include "ui/base/data_transfer_policy/data_transfer_endpoint.h"
#include "ui/gfx/codec/png_codec.h"

namespace ardia::desktop {

namespace {

void ReadOutsideTheCaller(DesktopClipboardReply reply) {
  ui::Clipboard* clipboard = ui::Clipboard::GetForCurrentThread();
  if (!clipboard) {
    std::move(reply).Run(base::Value(ErrorDict("no clipboard")));
    return;
  }
  ui::DataTransferEndpoint reader(ui::EndpointType::kDefault,
                                  {.notify_if_restricted = false});
  clipboard->ReadText(
      ui::ClipboardBuffer::kCopyPaste, reader,
      base::BindOnce(
          [](DesktopClipboardReply done, std::u16string text) {
            base::DictValue result;
            result.Set("text", base::UTF16ToUTF8(text));
            std::move(done).Run(base::Value(std::move(result)));
          },
          std::move(reply)));
}

void WriteOutsideTheCaller(std::u16string text,
                           bool confidential,
                           DesktopClipboardReply reply) {
  if (!ui::Clipboard::GetForCurrentThread()) {
    std::move(reply).Run(base::Value(ErrorDict("no clipboard")));
    return;
  }
  {
    ui::ScopedClipboardWriter writer(ui::ClipboardBuffer::kCopyPaste);
    writer.WriteText(std::move(text));
    if (confidential) {
      writer.MarkAsConfidential();
    }
  }
  std::move(reply).Run(base::Value(OkDict()));
}

void PostWrite(const base::DictValue& args,
               bool confidential,
               DesktopClipboardReply reply) {
  const std::string* text = args.FindString("text");
  if (!text) {
    std::move(reply).Run(base::Value(ErrorDict("no text")));
    return;
  }
  base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
      FROM_HERE,
      base::BindOnce(&WriteOutsideTheCaller, base::UTF8ToUTF16(*text),
                     confidential, std::move(reply)));
}

void WriteImageOutsideTheCaller(std::vector<uint8_t> png,
                                std::u16string text,
                                DesktopClipboardReply reply) {
  constexpr uint64_t kMaxPixels = 32 * 1024 * 1024;
  const auto bytes = std::span<const uint8_t>(png);
  const uint64_t width = base::U32FromBigEndian(bytes.subspan<16, 4>());
  const uint64_t height = base::U32FromBigEndian(bytes.subspan<20, 4>());
  if (!width || !height || width * height > kMaxPixels ||
      !ui::Clipboard::GetForCurrentThread()) {
    std::move(reply).Run(base::Value(ErrorDict("image cannot be copied")));
    return;
  }
  const SkBitmap bitmap = gfx::PNGCodec::Decode(png);
  if (bitmap.drawsNothing()) {
    std::move(reply).Run(base::Value(ErrorDict("invalid PNG")));
    return;
  }
  {
    ui::ScopedClipboardWriter writer(ui::ClipboardBuffer::kCopyPaste);
    if (!text.empty()) {
      writer.WriteText(text);
    }
    writer.WriteImage(bitmap);
  }
  std::move(reply).Run(base::Value(OkDict()));
}

}

void ReadDesktopClipboardText(DesktopClipboardReply reply) {
  base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
      FROM_HERE, base::BindOnce(&ReadOutsideTheCaller, std::move(reply)));
}

void WriteDesktopClipboardText(const base::DictValue& args,
                               DesktopClipboardReply reply) {
  PostWrite(args, false, std::move(reply));
}

void WriteConcealedDesktopClipboardText(const base::DictValue& args,
                                        DesktopClipboardReply reply) {
  PostWrite(args, true, std::move(reply));
}

void WriteDesktopClipboardImage(const base::DictValue& args,
                                DesktopClipboardReply reply) {
  constexpr size_t kMaxBytes = 16 * 1024 * 1024;
  const auto* mime = args.FindString("mime");
  const auto* data = args.FindString("data");
  const auto* text = args.FindString("text");
  if (!mime || *mime != "image/png" || !data ||
      data->size() > (kMaxBytes + 2) / 3 * 4 ||
      (args.contains("text") && (!text || text->size() > kMaxBytes))) {
    std::move(reply).Run(base::Value(ErrorDict("invalid clipboard image")));
    return;
  }
  auto png = base::Base64Decode(*data);
  if (!png || png->size() < 33 || png->size() > kMaxBytes) {
    std::move(reply).Run(base::Value(ErrorDict("invalid PNG data")));
    return;
  }
  base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
      FROM_HERE,
      base::BindOnce(&WriteImageOutsideTheCaller, std::move(*png),
                     text ? base::UTF8ToUTF16(*text) : std::u16string(),
                     std::move(reply)));
}

}
