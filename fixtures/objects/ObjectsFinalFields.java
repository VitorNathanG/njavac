public class ObjectsFinalFields {
    static int evaluated;

    int seenBefore = this.LIMIT + peek();
    final int LIMIT = 5;
    final byte SMALL = LIMIT * 2;
    final int FROM_STATIC = LATER + 1;
    static final int LATER = 40;
    final String NAME = "n" + LIMIT;
    final boolean ON = LIMIT > 3;
    final long WIDE = 1L << 40;
    final double RATIO = 0.5;
    final char LETTER = 'a' + 1;
    final Object NOTHING = null;
    byte narrowed = LIMIT;

    final int computed = evaluated + LIMIT;
    final int blank;
    final long chosen;
    final int[] items = {LIMIT, 2};

    ObjectsFinalFields(int value) {
        if (value > LIMIT) {
            blank = value;
            chosen = blank * 2L;
        } else {
            this.blank = value + 1;
            chosen = value > 0 ? this.blank : -1;
            if (chosen < 0) {
                return;
            }
        }
        items[0] += (int) chosen;
    }

    int peek() {
        return LIMIT + computed;
    }

    ObjectsFinalFields next() {
        evaluated++;
        return this;
    }

    String describe(int x) {
        switch (x) {
            case LIMIT:
                return "limit";
            case LIMIT + 1:
                return "above";
            default:
                return NAME == "n5" ? NAME : "other";
        }
    }

    int assignedByConstant() {
        int result;
        if (ON) {
            result = 1;
        }
        while (ON) {
            return result + SMALL;
        }
    }

    public static void main(String[] args) {
        ObjectsFinalFields a = new ObjectsFinalFields(9);
        System.out.println(a.seenBefore + " " + a.computed + " " + a.blank + " " + a.chosen);
        System.out.println(a.describe(5) + a.describe(6) + a.describe(7) + a.assignedByConstant());
        System.out.println(a.next().LIMIT + a.next().NAME + a.next().ON + evaluated);
        System.out.println(a.WIDE + " " + a.RATIO + " " + a.LETTER + " " + a.FROM_STATIC);
        System.out.println(a.SMALL + " " + a.narrowed + " " + a.items[0] + " " + a.NOTHING);
        ObjectsFinalFields b = new ObjectsFinalFields(3);
        System.out.println(b.blank + " " + b.chosen + " " + b.computed + " " + b.items[0]);
        System.out.println(new ObjectsFinalFields(0).items[0]);
        System.out.println((a.next().ON ? b.LIMIT : 0) + (b.NAME == a.NAME ? "same" : "different"));
        System.out.println(evaluated);
    }
}
