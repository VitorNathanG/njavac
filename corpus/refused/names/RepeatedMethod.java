public class RepeatedMethod {
    void run(int x) {}

    int run(int y) { // error: NJS0001
        return y;
    }
}
