// Standalone, prohibited-activation check. No folder chooser is created.
// Key equivalents go directly to an offscreen responder tree and counters.
#import "../native/MainPicker.m"

@interface SGMainCounters : NSObject
@property(nonatomic) NSUInteger declined;
@property(nonatomic) NSUInteger approved;
@end
@implementation SGMainCounters
- (void)decline:(id)sender { self.declined++; }
- (void)approve:(id)sender { self.approved++; }
@end

static NSEvent *key(unsigned short code, NSString *characters) {
    return [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
                      modifierFlags:0 timestamp:0 windowNumber:0 context:nil
                         characters:characters charactersIgnoringModifiers:characters
                          isARepeat:NO keyCode:code];
}

int main(void) {
    @autoreleasepool {
        NSApplication *app = NSApplication.sharedApplication;
        if (app.activationPolicy != NSApplicationActivationPolicyProhibited || app.isActive) return 1;
        NSString *longName = [@"item/" stringByPaddingToLength:675 withString:@"item/" startingAtIndex:0];
        NSString *exact = [NSString stringWithFormat:@"/Examples/%@Atlas 별빛 #1", longName];
        NSString *chosen = exact.decomposedStringWithCanonicalMapping;
        for (NSNumber *mode in @[@NO, @YES]) {
            BOOL once = mode.boolValue;
            if (mainScope(@"/Examples/Atlas", @"/Examples/atlas", once) ||
                mainScope(@"/Examples/A\nB", @"/Examples/A\nB", once) ||
                mainScope(@"/Examples/Main", @"/Examples/Other", once)) return 2;
            NSAlert *alert = mainScope(chosen, exact, once);
            if (!alert || alert.window.isVisible || alert.window.sheetParent || sg_main_owner(alert.window)) return 3;
            if (alert.buttons.count != 2 || ![alert.informativeText containsString:@"current HEAD"] ||
                ![alert.informativeText containsString:@"Linked records stay unverified"] ||
                ![alert.informativeText containsString:@"No Git writes or network access"] ||
                [alert.informativeText containsString:@"will not register"] != once ||
                [alert.informativeText containsString:@"Registration can later save"] == once) return 4;
            NSButton *cancel = alert.buttons.firstObject;
            NSButton *action = alert.buttons.lastObject;
            if (![cancel.title isEqualToString:@"Cancel"] ||
                ![action.title isEqualToString:once ? @"Open Main Once" : @"Read Main Only"]) return 5;
            if (action.keyEquivalent.length || ![cancel.keyEquivalent isEqualToString:@"\r"] ||
                cancel.keyEquivalentModifierMask || alert.window.defaultButtonCell != cancel.cell ||
                alert.window.initialFirstResponder != cancel) return 6;

            SGMainPath *scroll = (SGMainPath *)alert.accessoryView;
            NSTextView *path = (NSTextView *)scroll.documentView;
            // Canonical equivalence permits display. It must not rewrite
            // the kernel path or the string subsequently checked by Rust.
            if (!scroll.hasVerticalScroller || path.isEditable || path.isRichText ||
                ![[path.string dataUsingEncoding:NSUTF8StringEncoding]
                    isEqualToData:[exact dataUsingEncoding:NSUTF8StringEncoding]]) return 7;

            SGMainCounters *counter = [SGMainCounters new];
            cancel.target = action.target = counter;
            cancel.action = @selector(decline:);
            action.action = @selector(approve:);
            if (![alert.window performKeyEquivalent:key(53, @"\033")] || counter.declined != 1) return 8;
            if (![alert.window performKeyEquivalent:key(36, @"\r")] || counter.declined != 2) return 9;
            if (![alert.window performKeyEquivalent:key(76, @"\003")] || counter.declined != 3) return 10;
            if (counter.approved || app.isActive || alert.window.isVisible) return 11;
        }
        puts("Registration and one-time scope distinct, full path exact, Escape and both Enter keys cancel");
        return 0;
    }
}
