public class ObjectsConstructorChaining {
    static int calls;
    static ObjectsConstructorChaining last;

    int early;
    long earlyWide;
    String log = "init" + ++calls;
    int sum;
    final int fixed;

    ObjectsConstructorChaining(int a, long b, String c) {
        fixed = a;
        sum = a + (int) b + early;
        log += "|" + c + sum;
    }

    ObjectsConstructorChaining(int a) {
        this(trace("a", a), trace("b", a + 1), "one");
        log += "|int" + fixed;
    }

    ObjectsConstructorChaining(boolean flag, double wide) {
        this(flag ? 10 : 20, flag && wide > 1.0 ? 30L : 40L, flag ? "yes" : wide < 0 ? "neg" : "no");
        log += "|" + (flag ? wide : -wide);
    }

    ObjectsConstructorChaining(String s) {
        this(early = s == null ? 5 : 6, earlyWide = 4L, s);
    }

    ObjectsConstructorChaining(long p, int q) {
        this((early = q > 3 ? 7 : 8) * 2, q > 3 ? (this).early = 9 : 1, "assigned");
        if (q > 5) {
            return;
        }
        log += "|tail";
    }

    ObjectsConstructorChaining() {
        this(new ObjectsConstructorChaining(calls > 2 ? 1 : 2).fixed + calls + (this.calls = 40));
        last = this;
    }

    ObjectsConstructorChaining(char c) {
        this(c, c = 'x', "" + c);
        log += c;
    }

    static int trace(String name, int value) {
        System.out.println(name + value);
        return value;
    }

    void show() {
        System.out.println(fixed + " " + sum + " " + early + " " + earlyWide + " " + log + " " + calls);
    }

    public static void main(String[] args) {
        new ObjectsConstructorChaining(1, 2L, "direct").show();
        new ObjectsConstructorChaining(3).show();
        new ObjectsConstructorChaining(true, 2.5).show();
        new ObjectsConstructorChaining(false, 2.5).show();
        new ObjectsConstructorChaining(false, -1.0).show();
        new ObjectsConstructorChaining(1L, 2).show();
        new ObjectsConstructorChaining(1L, 4).show();
        new ObjectsConstructorChaining(1L, 6).show();
        new ObjectsConstructorChaining("text").show();
        new ObjectsConstructorChaining(args.length > 0 ? "" : null).show();
        new ObjectsConstructorChaining('a').show();
        new ObjectsConstructorChaining().show();
        System.out.println(last.fixed);
    }
}
