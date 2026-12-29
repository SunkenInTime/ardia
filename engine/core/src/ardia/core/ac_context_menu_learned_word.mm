#include "ardia/core/ac_context_menu_learned_word.h"

#import <AppKit/AppKit.h>

#include <utility>

#include "base/functional/bind.h"
#include "base/strings/sys_string_conversions.h"
#include "base/task/thread_pool.h"
#include "base/threading/scoped_blocking_call.h"

namespace ardiacore {

namespace {

NSSpellChecker* SharedSpellChecker() {
  @try {
    return NSSpellChecker.sharedSpellChecker;
  } @catch (id) {
    return nil;
  }
}

bool HasLearnedWord(NSSpellChecker* checker, const std::u16string& word) {
  base::ScopedBlockingCall scoped_blocking_call(FROM_HERE,
                                                base::BlockingType::MAY_BLOCK);
  @autoreleasepool {
    @try {
      return [checker hasLearnedWord:base::SysUTF16ToNSString(word)];
    } @catch (id) {
      return false;
    }
  }
}

}

void AskForLearnedWord(const std::u16string& word,
                       base::OnceCallback<void(bool learned)> callback) {
  base::ThreadPool::PostTaskAndReplyWithResult(
      FROM_HERE,
      {base::MayBlock(), base::TaskPriority::USER_BLOCKING,
       base::TaskShutdownBehavior::CONTINUE_ON_SHUTDOWN},
      base::BindOnce(&HasLearnedWord, SharedSpellChecker(), word),
      std::move(callback));
}

}
