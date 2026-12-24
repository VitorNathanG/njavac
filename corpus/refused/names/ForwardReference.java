public class ForwardReference {
    static int x = y; // error: NJS0001
    static int y = 1;
}
