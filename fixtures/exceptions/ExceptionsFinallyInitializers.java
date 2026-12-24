class Counted {
    static int created;
    static final int START;

    static {
        int start = 1;
        try {
            start = Integer.parseInt("x");
        } catch (NumberFormatException e) {
            start = 2;
        } finally {
            START = start * 10;
        }
    }

    final int id;
    final String name;
    int size;

    {
        try {
            size = Integer.parseInt("7");
        } finally {
            created++;
        }
    }

    Counted(long unused, int id) {
        try {
            if (id > 1) {
                return;
            }
            size += id;
        } finally {
            this.id = id + START;
            name = "long";
        }
        size = -size;
    }

    Counted(int id) {
        this.id = id;
        try {
            try {
                return;
            } finally {
                size++;
            }
        } finally {
            name = "int" + size;
        }
    }
}

public class ExceptionsFinallyInitializers {
    static void show(Counted it) {
        System.out.println(it.id + " " + it.name + " " + it.size + " " + Counted.created);
    }

    public static void main(String[] args) {
        show(new Counted(1L, 1));
        show(new Counted(1L, 2));
        show(new Counted(3));
    }
}
