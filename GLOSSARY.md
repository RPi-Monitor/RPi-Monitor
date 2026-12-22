# RPi-Monitor

This glossary defines the language used to discuss the RPi-Monitor daemon and
the values it collects and presents.

**KPI**:
A value RPi-Monitor observes or derives about the monitored system.
_Avoid_: metric, datapoint

**Collection cycle**:
One pass in which RPi-Monitor refreshes the KPIs that are due and makes their
current values available to the rest of the application.
_Avoid_: poll, sampling tick

**Cycle snapshot**:
The complete current view of the configured KPIs associated with one
collection cycle.
_Avoid_: partial batch
