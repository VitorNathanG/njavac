public class ObjectsInitializerBlocks {
    static int created;

    static {
        created = 3;
    }

    final int size;
    final String kind;
    int[] squares;
    int total;

    {
        int next = ++created;
        long scaled = next + 3L;
        size = next % 3 + 2;
        squares = new int[size];
        for (int i = 0; i < size; i++) {
            int square = i * i;
            if (square > scaled) {
                break;
            }
            squares[i] = square;
        }
        this.later = (int) scaled;
    }

    int afterFirst = total + size;

    {
        switch (size) {
            case 2:
                kind = "two";
                break;
            case 3:
                kind = "three";
                break;
            default:
                kind = "many";
        }
        String prefix = kind + size;
        int i = 0;
        outer:
        while (true) {
            double step = i / 2.0;
            for (int j = 0; j < 3; j++) {
                if (step + j > size) {
                    prefix += "!";
                    break outer;
                }
                total += j;
            }
            i++;
        }
        text = prefix + (total > 5 ? "+" : "-");
        switch (prefix) {
            case "two2!":
                this.text += "a";
                break;
            case "many4!":
                this.text += i;
        }
    }

    String text;
    int later;
    int reset = later;

    {
        later++;
        this.reset += later;
    }

    ObjectsInitializerBlocks() {
    }

    ObjectsInitializerBlocks(int i) {
        int next = i;
        total += next;
    }

    ObjectsInitializerBlocks(long total, double step, ObjectsInitializerBlocks other) {
        super();
        long j = total;
        while (j > 0) {
            this.total += (int) (j * step);
            j--;
        }
        text += other.text;
    }

    ObjectsInitializerBlocks(String text) {
        this(text == null ? 1 : 2);
        this.text += text;
    }

    void show() {
        System.out.println(size + " " + kind + " " + total + " " + afterFirst + " " + text);
        System.out.println(later + " " + reset + " " + squares.length + " " + squares[size - 1]);
    }

    public static void main(String[] args) {
        ObjectsInitializerBlocks first = new ObjectsInitializerBlocks();
        first.show();
        new ObjectsInitializerBlocks(7).show();
        new ObjectsInitializerBlocks(3L, 1.5, first).show();
        new ObjectsInitializerBlocks("s").show();
        System.out.println(created);
    }
}
