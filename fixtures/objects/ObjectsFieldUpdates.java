public class ObjectsFieldUpdates {
    static int calls;

    boolean z;
    byte b = 127;
    short h = -32768;
    char c = 'a';
    int i = 10;
    long l = 1L << 33;
    float f = 1.5f;
    double d = 2.5;
    String s = "s";
    Object o = "o";
    ObjectsFieldUpdates next;

    ObjectsFieldUpdates get(String name) {
        System.out.print(name + calls++ + " ");
        return this;
    }

    static int rhs(int value) {
        System.out.print("r ");
        return value;
    }

    void implicit() {
        i = 1;
        i += 2;
        i++;
        --i;
        int used = i++ + ++i;
        l *= 3;
        long wide = l-- - --l;
        d /= 2;
        double real = d++ + ++d;
        b += 200;
        h--;
        c++;
        f %= 1;
        z |= i > 0;
        z ^= false;
        s += i;
        o += "x" + l;
        System.out.println(used + " " + wide + " " + real + " " + b + " " + h + " " + c);
        System.out.println(f + " " + z + " " + s + " " + o + " " + i + " " + l + " " + d);
        next = this;
        next.next.next.i <<= 3;
        System.out.println(this.i + " " + (this.i = 4) + " " + (next.i >>>= 1));
    }

    static void through(ObjectsFieldUpdates p) {
        p.get("a").i = rhs(3);
        p.get("b").l = rhs(4);
        p.get("c").d = rhs(5);
        p.get("d").s = "t" + rhs(6);
        System.out.println(p.i + " " + p.l + " " + p.d + " " + p.s);
        System.out.println(p.get("e").i = rhs(7));
        System.out.println(p.get("f").l = rhs(8));
        System.out.println(p.get("g").d = rhs(9));
        System.out.println(p.get("h").s = "u" + rhs(10));
        p.get("i").i += rhs(1);
        p.get("j").l -= rhs(2);
        p.get("k").d *= rhs(3);
        p.get("l").s += rhs(4);
        p.get("m").o += "v" + rhs(5);
        System.out.println(p.i + " " + p.l + " " + p.d + " " + p.s + " " + p.o);
        System.out.println(p.get("n").i <<= rhs(2));
        System.out.println(p.get("o").l |= rhs(1));
        System.out.println(p.get("p").d += rhs(1));
        System.out.println(p.get("q").s += rhs(1));
        System.out.println(p.get("r").b += rhs(300));
        System.out.println(p.get("s").c -= rhs(1));
        p.get("t").i++;
        p.get("u").l--;
        ++p.get("v").d;
        --p.get("w").f;
        System.out.println(p.i + " " + p.l + " " + p.d + " " + p.f);
        System.out.println(p.get("x").i++ + ++p.get("y").i);
        System.out.println(p.get("x").l-- - --p.get("y").l);
        System.out.println(p.get("x").d++ + --p.get("y").d);
        System.out.println(p.get("x").b++ + ++p.get("y").b);
        System.out.println(p.get("x").h++ + " " + p.get("y").c--);
        System.out.println(p.i + " " + p.l + " " + p.d + " " + p.b + " " + p.h + " " + p.c);
    }

    public static void main(String[] args) {
        ObjectsFieldUpdates p = new ObjectsFieldUpdates();
        p.implicit();
        through(p);
        ObjectsFieldUpdates q = new ObjectsFieldUpdates();
        ObjectsFieldUpdates old = q;
        q.next = q = new ObjectsFieldUpdates();
        System.out.println((old.next == q) + " " + (q.next == null));
        q.i = q.i++ + q.i;
        System.out.println(q.i);
        q.i += q.i++ * (q.i = 2);
        System.out.println(q.i);
        int[] a = {1, 2};
        a[q.i = 1] += q.i;
        System.out.println(a[1] + " " + q.i);
        if (q.z = true) {
            System.out.println(q.z ? "set" : "unset");
        }
        while (q.i++ < 5) {
            q.z = !q.z;
        }
        System.out.println(q.i + " " + q.z);
        switch (q.i) {
            case 6:
                System.out.println("six");
                break;
            default:
                System.out.println("other");
        }
    }
}
