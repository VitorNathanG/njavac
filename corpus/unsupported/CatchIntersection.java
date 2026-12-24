interface Coded {
}

class First extends RuntimeException implements Coded {
}

class Second extends RuntimeException implements Coded {
}

public class CatchIntersection {
    public static void main(String[] args) {
        try {
            System.out.println();
        } catch (First | Second e) { // error: NJS1001
        }
    }
}
