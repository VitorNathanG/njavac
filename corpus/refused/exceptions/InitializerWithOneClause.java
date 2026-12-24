public class InitializerWithOneClause {
    int value = read(); // error: NJS0001

    InitializerWithOneClause() throws Exception {
    }

    InitializerWithOneClause(int a) {
    }

    static int read() throws Exception {
        return 1;
    }
}
