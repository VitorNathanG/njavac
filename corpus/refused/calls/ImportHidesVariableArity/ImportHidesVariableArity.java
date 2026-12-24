import static p.ByName.m;
import static p.OnDemand.*;

public class ImportHidesVariableArity {
    static void call() {
        m(1, 2); // error: NJS0001
    }
}
