public class StatementBeforeSuper {
    StatementBeforeSuper() {
        int x = 1;
        super(); // error: NJS1001
    }
}
