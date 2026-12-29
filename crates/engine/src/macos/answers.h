#pragma once

#import <Foundation/Foundation.h>

namespace ardia_answers {

inline id ParseAnswer(const char *reply) {
  if (!reply) return nil;
  NSData *data = [NSData dataWithBytes:reply length:strlen(reply)];
  id parsed = [NSJSONSerialization JSONObjectWithData:data options:NSJSONReadingFragmentsAllowed error:nil];
  return parsed == NSNull.null ? nil : parsed;
}

inline NSString *TextAt(id object, NSString *key) {
  id value = [object isKindOfClass:NSDictionary.class] ? ((NSDictionary *)object)[key] : nil;
  return [value isKindOfClass:NSString.class] && [value length] ? value : nil;
}

inline NSArray<NSDictionary<NSString *, NSString *> *> *MenuItems(id answer) {
  NSMutableArray *items = [NSMutableArray array];
  if (![answer isKindOfClass:NSArray.class]) return items;
  for (id item in (NSArray *)answer) {
    NSString *ident = TextAt(item, @"id");
    NSString *title = TextAt(item, @"title");
    if (!ident || !title) continue;
    NSString *replaces = TextAt(item, @"replaces");
    [items addObject:replaces ? @{@"id" : ident, @"title" : title, @"replaces" : replaces} : @{@"id" : ident, @"title" : title}];
  }
  return items;
}

inline NSDictionary<NSString *, id> *ContextMenuRun(id answer) {
  return [answer isKindOfClass:NSDictionary.class] ? answer : nil;
}

inline NSArray<NSString *> *ChosenPaths(id answer) {
  if (![answer isKindOfClass:NSDictionary.class] || ![((NSDictionary *)answer)[@"handled"] isEqual:@YES]) return nil;
  id paths = ((NSDictionary *)answer)[@"paths"];
  NSMutableArray<NSString *> *picks = [NSMutableArray array];
  for (id path in [paths isKindOfClass:NSArray.class] ? paths : @[])
    if ([path isKindOfClass:NSString.class] && [path length]) [picks addObject:path];
  return picks;
}

}
