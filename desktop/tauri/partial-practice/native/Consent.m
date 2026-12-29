#import <AppKit/AppKit.h>
#include <stdbool.h>
#include <string.h>

typedef bool (*Stopped)(const void *);
typedef void (*Finish)(void *, int, const uint8_t *, size_t);

static BOOL ready(NSWindow *owner) {
    return owner && NSApp.isActive && NSApp.keyWindow == owner && owner.isVisible &&
           !owner.isMiniaturized && !owner.attachedSheet && !owner.sheetParent &&
           !NSApp.modalWindow;
}

// The URL is only a representation of the supplied folder. Specifying the
// directory bit avoids a filesystem query. Never repair a changed spelling.
static NSData *exactPath(NSURL *url, NSData *original) {
    if (!url.isFileURL || !url.hasDirectoryPath || url.host.length || url.baseURL) return nil;
    NSData *bytes = [url.path dataUsingEncoding:NSUTF8StringEncoding];
    return [bytes isEqualToData:original] ? bytes : nil;
}

static NSURL *directoryURL(NSData *original) {
    NSString *path = [[NSString alloc] initWithData:original encoding:NSUTF8StringEncoding];
    if (![path hasPrefix:@"/"] ||
        [path containsString:@"//"] || [path containsString:@"/./"] || [path containsString:@"/../"] ||
        [path containsString:@":"] || [path containsString:@"\\"] ||
        [path rangeOfCharacterFromSet:NSCharacterSet.controlCharacterSet].location != NSNotFound) {
        return nil;
    }
    NSURL *url = [NSURL fileURLWithPath:path isDirectory:YES];
    return exactPath(url, original) ? url : nil;
}

static NSString *tip(const uint8_t *bytes) {
    if (!bytes) return nil;
    BOOL nonzero = NO;
    for (size_t i = 0; i < 40; i++) {
        uint8_t b = bytes[i];
        if (!(('0' <= b && b <= '9') || ('a' <= b && b <= 'f'))) return nil;
        if (b != '0') nonzero = YES;
    }
    return nonzero ? [[NSString alloc] initWithBytes:bytes length:40 encoding:NSASCIIStringEncoding] : nil;
}

// Only these two buttons have a choice action. The review is literal text,
// with no editable path, draggable proxy or system directory browser.
@interface SGPracticeFolders : NSView
@property(nonatomic, copy) NSArray<NSURL *> *urls;
@property(nonatomic, copy) NSArray<NSData *> *originals;
@property(nonatomic, copy) NSArray<NSString *> *heads;
@property(nonatomic, strong) NSButton *mainButton;
@property(nonatomic, strong) NSButton *linkedButton;
@property(nonatomic, strong) NSTextField *branch;
@property(nonatomic, strong) NSTextField *head;
@property(nonatomic, strong) NSButton *readButton;
@property(nonatomic, weak) NSButton *cancelButton;
@property(nonatomic) int selection;
- (void)choose:(NSButton *)sender;
- (NSData *)selectedPath;
@end

@implementation SGPracticeFolders
- (void)choose:(NSButton *)sender {
    if (sender != self.mainButton && sender != self.linkedButton) return;
    BOOL linked = sender == self.linkedButton;
    self.mainButton.state = linked ? NSControlStateValueOff : NSControlStateValueOn;
    self.linkedButton.state = linked ? NSControlStateValueOn : NSControlStateValueOff;
    self.selection = linked ? 2 : 1;
    self.branch.stringValue = linked ? @"Linked · branch topic" : @"Main · branch main";
    self.head.stringValue = [@"HEAD  " stringByAppendingString:self.heads[self.selection - 1]];
    self.readButton.title = linked ? @"Read Linked Only" : @"Read Main Only";
    self.readButton.enabled = YES;
}

- (NSData *)selectedPath {
    if (!self.readButton.enabled || (self.selection != 1 && self.selection != 2)) return nil;
    BOOL linked = self.selection == 2;
    if (self.mainButton.state != (linked ? NSControlStateValueOff : NSControlStateValueOn) ||
        self.linkedButton.state != (linked ? NSControlStateValueOn : NSControlStateValueOff)) return nil;
    NSUInteger index = self.selection - 1;
    return exactPath(self.urls[index], self.originals[index]);
}

// Assigning a default button gives it Return, replacing any prior Escape
// equivalent. Handle cancellation locally, including keypad Enter.
- (BOOL)performKeyEquivalent:(NSEvent *)event {
    if (event.type == NSEventTypeKeyDown &&
        (event.keyCode == 53 || event.keyCode == 36 || event.keyCode == 76)) {
        NSButton *button = self.cancelButton;
        if (self.window && button.window == self.window && button.enabled) {
            [button performClick:nil];
            return YES;
        }
    }
    return [super performKeyEquivalent:event];
}
@end

static NSAlert *folderReview(const uint8_t *mainPath, size_t mainLen,
                             const uint8_t *linkedPath, size_t linkedLen,
                             const uint8_t *mainHead, const uint8_t *linkedHead) {
    static const char mainSuffix[] = "/main-parent/main";
    static const char linkedSuffix[] = "/selected/linked";
    const size_t mainTail = sizeof(mainSuffix) - 1;
    const size_t linkedTail = sizeof(linkedSuffix) - 1;
    if (!mainPath || !linkedPath || mainLen >= 1024 || linkedLen >= 1024 ||
        mainLen <= mainTail || linkedLen <= linkedTail ||
        mainLen - mainTail != linkedLen - linkedTail) return nil;
    size_t root = mainLen - mainTail;
    if (memcmp(mainPath, linkedPath, root) || memcmp(mainPath + root, mainSuffix, mainTail) ||
        memcmp(linkedPath + root, linkedSuffix, linkedTail)) return nil;

    NSData *mainBytes = [NSData dataWithBytes:mainPath length:mainLen];
    NSData *linkedBytes = [NSData dataWithBytes:linkedPath length:linkedLen];
    NSURL *main = directoryURL(mainBytes);
    NSURL *linked = directoryURL(linkedBytes);
    NSString *first = tip(mainHead);
    NSString *second = tip(linkedHead);
    if (!main || !linked || !first || !second || [first isEqualToString:second]) return nil;

    NSAlert *alert = [NSAlert new];
    alert.messageText = @"Choose one practice folder";
    alert.informativeText =
        @"Review the original HEAD below. Reading rechecks it and Main's shared Git metadata and refs "
         @"and copies Git objects to temporary private storage. Other linked folders stay closed "
         @"and unverified.\n\nNo registration, Git writes or network access.";

    SGPracticeFolders *body = [[SGPracticeFolders alloc] initWithFrame:NSMakeRect(0, 0, 440, 110)];
    body.urls = @[main, linked];
    body.originals = @[mainBytes, linkedBytes];
    body.heads = @[first, second];
    body.mainButton = [NSButton radioButtonWithTitle:@"main-parent/main" target:body action:@selector(choose:)];
    body.linkedButton = [NSButton radioButtonWithTitle:@"selected/linked" target:body action:@selector(choose:)];
    body.mainButton.frame = NSMakeRect(0, 84, 440, 24);
    body.linkedButton.frame = NSMakeRect(0, 58, 440, 24);
    body.branch = [NSTextField labelWithString:@"Select a folder to review its branch and HEAD."];
    body.branch.frame = NSMakeRect(0, 24, 440, 22);
    body.head = [NSTextField labelWithString:@""];
    body.head.font = [NSFont userFixedPitchFontOfSize:13];
    body.head.frame = NSMakeRect(0, 0, 440, 22);
    for (NSView *view in @[body.mainButton, body.linkedButton, body.branch, body.head]) {
        [body addSubview:view];
    }
    alert.accessoryView = body;
    NSButton *cancel = [alert addButtonWithTitle:@"Cancel"];
    body.cancelButton = cancel;
    body.readButton = [alert addButtonWithTitle:@"Read Selected Only"];
    body.readButton.enabled = NO;
    [alert layout];
    body.mainButton.state = body.linkedButton.state = NSControlStateValueOff;
    body.readButton.keyEquivalent = @"";
    cancel.keyEquivalentModifierMask = 0;
    alert.window.defaultButtonCell = (NSButtonCell *)cancel.cell;
    alert.window.initialFirstResponder = cancel;
    return alert;
}

void sg_partial_choose(NSWindow *owner, const uint8_t *mainPath, size_t mainLen,
                       const uint8_t *linkedPath, size_t linkedLen,
                       const uint8_t *mainHead, const uint8_t *linkedHead,
                       void *context, Stopped stopped, Finish finish) {
    @autoreleasepool {
        if (![NSThread isMainThread] || !ready(owner) || stopped(context)) {
            finish(context, 0, NULL, 0);
            return;
        }
        NSAlert *alert = folderReview(mainPath, mainLen, linkedPath, linkedLen, mainHead, linkedHead);
        if (!alert || !ready(owner) || stopped(context)) {
            finish(context, alert ? 0 : -1, NULL, 0);
            return;
        }

        SGPracticeFolders *body = (SGPracticeFolders *)alert.accessoryView;
        __weak NSWindow *parent = owner;
        __weak NSWindow *presented = alert.window;
        __block void *pending = context;
        __block BOOL cancelling = NO;
        __block BOOL completed = NO;
        __block NSModalResponse response = NSModalResponseCancel;

        // The callback and timer share the main run loop. Neither a stale
        // completion nor a quick retry can consume an attached sheet.
        void (^retire)(NSTimer *) = ^(NSTimer *timer) {
            NSWindow *window = parent;
            NSWindow *sheet = presented;
            if (!pending || (sheet && (sheet.sheetParent || window.attachedSheet == sheet))) return;
            [timer invalidate];
            void *answer = pending;
            pending = NULL;
            if (cancelling || stopped(answer) || response != NSAlertSecondButtonReturn) {
                finish(answer, 0, NULL, 0);
                return;
            }
            // Rust copies the selected URL's bytes during this callback.
            __attribute__((objc_precise_lifetime)) NSData *path = ready(window) ? [body selectedPath] : nil;
            if (!path) {
                finish(answer, -1, NULL, 0);
                return;
            }
            finish(answer, body.selection, path.bytes, path.length);
        };
        NSTimer *timer = [NSTimer timerWithTimeInterval:0.10 repeats:YES block:^(NSTimer *timer) {
            NSWindow *window = parent;
            NSWindow *sheet = presented;
            if (!pending) { [timer invalidate]; return; }
            if (!completed && !cancelling) {
                if (NSApp.isActive && window.isVisible && !window.isMiniaturized &&
                    sheet && window.attachedSheet == sheet &&
                    (NSApp.keyWindow == sheet || NSApp.keyWindow == window) && !stopped(pending)) return;
                cancelling = YES;
                if (window && sheet && window.attachedSheet == sheet) {
                    [window endSheet:sheet returnCode:NSModalResponseCancel];
                }
            }
            retire(timer);
        }];
        [[NSRunLoop mainRunLoop] addTimer:timer forMode:NSRunLoopCommonModes];
        [alert beginSheetModalForWindow:owner completionHandler:^(NSModalResponse result) {
            completed = YES;
            response = result;
            // Let AppKit restore the initiating window as key before checking
            // it again. The timer handles any remaining detach animation.
            dispatch_async(dispatch_get_main_queue(), ^{ retire(timer); });
        }];
        if (pending && owner.attachedSheet == alert.window) {
            [alert.window makeFirstResponder:alert.buttons.firstObject];
        }
    }
}

// The hidden check must exercise the native control with this launch's
// actual URLs. It cannot present a sheet or activate a live Read button.
void sg_partial_probe(NSWindow *owner, const uint8_t *mainPath, size_t mainLen,
                      const uint8_t *linkedPath, size_t linkedLen,
                      const uint8_t *mainHead, const uint8_t *linkedHead,
                      int step, void *context, Stopped stopped, Finish finish) {
    @autoreleasepool {
        if (![NSThread isMainThread] || !owner || owner.isVisible || NSApp.isActive ||
            NSApp.activationPolicy != NSApplicationActivationPolicyProhibited ||
            step < 0 || step > 2 || stopped(context)) {
            finish(context, -1, NULL, 0);
            return;
        }
        NSAlert *alert = folderReview(mainPath, mainLen, linkedPath, linkedLen, mainHead, linkedHead);
        SGPracticeFolders *body = (SGPracticeFolders *)alert.accessoryView;
        if (!body || alert.window.isVisible || body.selection || body.readButton.enabled) {
            finish(context, -1, NULL, 0);
            return;
        }
        if (step == 0) {
            finish(context, 0, NULL, 0);
            return;
        }
        NSButton *choice = step == 1 ? body.mainButton : body.linkedButton;
        [choice performClick:nil];
        __attribute__((objc_precise_lifetime)) NSData *selected = [body selectedPath];
        if (body.selection != step || !selected || alert.window.isVisible ||
            NSApp.isActive || owner.isVisible || stopped(context)) {
            finish(context, -1, NULL, 0);
            return;
        }
        finish(context, step, selected.bytes, selected.length);
    }
}
