class Caught {
    static final int FIRST;
    static int log;

    static {
        int value;
        try {
            value = Integer.parseInt("x1");
        } catch (NumberFormatException e) {
            value = 7;
        }
        FIRST = value;
    }

    final int size;
    int loaded = 1;

    {
        try {
            loaded = open(loaded);
            log += 1;
        } catch (Exception e) {
            log += 10;
            loaded = -loaded;
        }
    }

    Caught(long seed, int limit) {
        this.size = limit;
    }

    Caught(int limit) {
        int checked;
        try {
            checked = open(limit);
        } catch (Exception e) {
            checked = e.getMessage().length();
        }
        size = checked;
    }

    static int open(int value) throws Exception {
        if (value > 0 && value < 3) {
            throw new Exception("value " + value);
        }
        return value;
    }
}

public class ExceptionsCatchInitializers {
    public static void main(String[] args) {
        System.out.println(Caught.FIRST);
        System.out.println(new Caught(1L, 4).size + " " + new Caught(5).size + " " + new Caught(2).size);
        System.out.println(Caught.log + " " + new Caught(9).loaded);
    }
}
