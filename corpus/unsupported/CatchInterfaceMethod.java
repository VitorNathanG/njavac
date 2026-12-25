interface Coded {
    int code();
}

class First extends RuntimeException implements Coded {
    public int code() {
        return 1;
    }
}

class Second extends RuntimeException implements Coded {
    public int code() {
        return 2;
    }
}

public class CatchInterfaceMethod {
    public static void main(String[] args) {
        try {
            throw args.length == 0 ? new First() : new Second();
        } catch (First | Second e) {
            System.out.println(e.code()); // error: NJS1001
        }
    }
}
