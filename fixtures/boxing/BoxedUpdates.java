public class BoxedUpdates {
    static Long total = 1L;
    static Byte small = 127;
    Double real = 1.5;
    Integer[] array = {5, 127, null};
    static StringBuilder log = new StringBuilder();

    BoxedUpdates self() {
        log.append("self ");
        return this;
    }

    static int index(int i) {
        log.append("index ");
        return i;
    }

    static class Inner {
        private Integer hidden = 1;
        private static Character letter = 'a';
    }

    public static void main(String[] args) {
        Integer i = 1000;
        Integer before = i;
        Integer old = i++;
        System.out.println(old == before);
        System.out.println(i + " " + old);
        Integer now = ++i;
        System.out.println(now == i);
        i--;
        --i;
        System.out.println(i);

        Long l = 9L;
        System.out.println(l++ + ++l);
        l--;
        System.out.println(l-- - --l);
        l += 1;
        l <<= 33;
        System.out.println(l);
        System.out.println(l >>>= 32);
        long stored = l = 8L;
        System.out.println(stored);

        Double d = 2.0;
        d++;
        d /= 4;
        System.out.println(d);
        System.out.println(d *= 2);
        Float f = 1f;
        System.out.println(f-- - f);
        Short s = 32767;
        s++;
        System.out.println(s);
        Character c = 'y';
        System.out.println(++c);
        Boolean b = true;
        b &= false;
        b |= true;
        System.out.println(b ^= true);

        System.out.println(total++ + " " + ++total);
        total *= 5;
        total -= 5L;
        System.out.println(total);
        small++;
        System.out.println(small);

        BoxedUpdates o = new BoxedUpdates();
        o.self().real *= 3;
        System.out.println(o.self().real++);
        System.out.println(--o.self().real);
        o.self().array[index(0)] += 2;
        System.out.println(o.self().array[index(0)]++);
        System.out.println(++o.self().array[index(1)]);
        o.array[1]--;
        System.out.println(o.array[0] + o.array[1]);
        System.out.println(log);
        try {
            o.array[2]++;
        } catch (NullPointerException e) {
            System.out.println("null");
        }

        Inner inner = new Inner();
        inner.hidden += 4;
        System.out.println(inner.hidden++ + ++inner.hidden);
        System.out.println(Inner.letter++);
        System.out.println(++Inner.letter);

        // Parentheses around the variable.
        (i) += 5;
        ((i))++;
        --(i);
        System.out.println(i);
        int primitive = 3;
        primitive += i;
        primitive <<= l;
        System.out.println(primitive);
        String text = "n";
        text += i;
        System.out.println(text);
    }
}
