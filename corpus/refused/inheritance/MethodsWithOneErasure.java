import java.util.List;

class MethodsWithOneErasure {
    void take(List<String> values) {
    }

    void take(List<Integer> values) { // error: NJS0001
    }
}
